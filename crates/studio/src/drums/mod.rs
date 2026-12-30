//! A drum track's instrument: a sound of ours or a synth on each pad, mixed into one.

mod sounds;
mod voice;

use std::sync::Arc;

use tern_engine::{Event, Transport};
use tern_session::synth::{self, Audio};
use tern_song::{File, Id, Instrument, Pad, PadSource};

pub use self::sounds::Sounds;
use self::voice::{Shape, Voice};
use crate::{
    load::patch,
    track::{FRAMES, Source, Strip},
};

/// Below full scale, so that several pads at once still fit.
const HEADROOM: f32 = 0.6;
/// Hits that can sound at once: one for every pad, and those still fading out.
const VOICES: usize = 96;
/// Seconds to cut off a hit that another on its pad takes over from, and one that is choked. Not at
/// once, which would click.
const RETRIGGER: f32 = 0.002;
const CHOKE: f32 = 0.004;
/// Seconds for a pad's volume or pan to go from one end to the other, so that a change does not
/// click.
const TURN: f32 = 0.005;
/// In place of the note of a pad that has been taken away and is still sounding. Nothing plays it.
const GONE: u8 = u8::MAX;

enum Kind {
    Sample(Shape),
    Tern {
        /// What the song calls its patch, and the patch itself, if there is one.
        key: String,
        patch: Option<String>,
        /// Its synth, once that is made. Until then the pad is silent.
        audio: Option<Box<Audio>>,
        seed: u64,
        /// What it plays, before the hit's pitch.
        note: i32,
        /// What it is holding.
        held: Option<u8>,
    },
    /// A pad that this version cannot play.
    Silent,
}

struct Slot {
    /// The note that plays it.
    note: u8,
    choke: u8,
    /// The gain on the left and on the right, as set and as it is by now.
    levels: [f32; 2],
    now: [f32; 2],
    kind: Kind,
}

impl Slot {
    /// A pad as the song has it, with no synth yet.
    fn new(file: &File, track: Id, pad: &Pad, rate: f32, solo: bool) -> (Self, Option<String>) {
        let mut warning = None;
        let kind = match &pad.source {
            &PadSource::Sample {
                ref sound,
                tune,
                start,
                decay,
                tone,
                drive,
            } => match Sounds::find(sound) {
                Some(sound) => {
                    Kind::Sample(Shape::new(rate, sound, tune, start, decay, tone, drive))
                }
                None => {
                    warning = Some(format!("there is no sound \"{sound}\""));
                    Kind::Silent
                }
            },
            PadSource::Tern {
                patch: key,
                note,
                tune,
                ..
            } => {
                let found = patch(file, key);
                if found.is_none() {
                    warning = Some(format!("there is no patch \"{key}\""));
                }
                Kind::Tern {
                    key: key.clone(),
                    patch: found,
                    audio: None,
                    seed: u64::from(track) << 8 | u64::from(pad.note),
                    note: i32::from(*note) + i32::from(*tune),
                    held: None,
                }
            }
            // The song has said so.
            PadSource::Unknown(_) => Kind::Silent,
        };
        let levels = levels(pad, solo);
        let slot = Self {
            note: pad.note,
            choke: pad.choke,
            levels,
            now: levels,
            kind,
        };
        (slot, warning)
    }

    /// Lets go of its synth's note.
    fn release(&mut self) {
        if let Kind::Tern { audio, held, .. } = &mut self.kind
            && let Some(note) = held.take()
            && let Some(audio) = audio
        {
            audio.play(Event::NoteOff { note });
        }
    }

    /// Whether `old` can go on as this pad: the same kind of thing, and for a synth the same patch.
    fn follows(&self, old: &Slot) -> bool {
        match (&self.kind, &old.kind) {
            (Kind::Sample(_), Kind::Sample(_)) => self.note == old.note,
            (
                Kind::Tern { key, patch, .. },
                Kind::Tern {
                    key: was,
                    patch: had,
                    ..
                },
            ) => key == was && patch == had,
            _ => false,
        }
    }

    /// Takes over what `old` has going.
    fn take(&mut self, old: &mut Slot) {
        self.now = old.now;
        if let (
            Kind::Tern {
                audio, held, note, ..
            },
            Kind::Tern {
                audio: had,
                held: holding,
                note: played,
                ..
            },
        ) = (&mut self.kind, &mut old.kind)
        {
            *audio = had.take();
            *held = holding.take();
            // Or its key would be let go on the wrong note.
            if note != played
                && let (Some(audio), Some(note)) = (audio, held.take())
            {
                audio.play(Event::NoteOff { note });
            }
        }
    }
}

pub struct Drums {
    rate: f32,
    track: Id,
    sounds: Arc<Sounds>,
    pads: Vec<Slot>,
    /// Never longer than `VOICES`, and never grown past what is reserved for it.
    voices: Vec<Voice>,
    /// What one pad makes, before its levels.
    scratch: [Box<[f32]>; 2],
    /// Whether its synths are to do less work, also those still to be made.
    lean: bool,
}

fn levels(pad: &Pad, solo: bool) -> [f32; 2] {
    if pad.mute || (solo && !pad.solo) {
        return [0.0; 2];
    }
    let strip = Strip {
        gain_db: pad.gain_db,
        pan: pad.pan,
        mute: false,
        solo: false,
    };
    strip.levels().map(|side| side * HEADROOM)
}

/// Adds a pad's sound to one side, going from its level by now towards the one that is set.
fn mix(out: &mut [f32], from: &[f32], now: &mut f32, to: f32, step: f32) {
    if *now == to {
        out.iter_mut().zip(from).for_each(|(o, s)| *o += s * to);
        return;
    }
    for (o, s) in out.iter_mut().zip(from) {
        *now += (to - *now).clamp(-step, step);
        *o += s * *now;
    }
}

impl Drums {
    /// The kit of one track, and what will not sound as it should. Its synths are still to be
    /// made, one at a time, with `build_next`. `sounds` must be made for `rate`.
    pub fn new(
        file: &File,
        track: Id,
        pads: &[Pad],
        rate: f32,
        sounds: Arc<Sounds>,
    ) -> (Self, Vec<String>) {
        let mut drums = Self {
            rate,
            track,
            sounds,
            pads: Vec::new(),
            voices: Vec::with_capacity(VOICES),
            scratch: [vec![0.0; FRAMES].into(), vec![0.0; FRAMES].into()],
            lean: false,
        };
        let warnings = drums.set(file, pads);
        (drums, warnings)
    }

    /// Changes the pads under whatever is sounding. A synth whose patch is the same goes on as it
    /// is, and what is taken away fades out.
    fn set(&mut self, file: &File, pads: &[Pad]) -> Vec<String> {
        let solo = pads.iter().any(|p| p.solo);
        let mut old: Vec<Option<Slot>> = std::mem::take(&mut self.pads)
            .into_iter()
            .map(Some)
            .collect();
        // Where each of the old has gone to.
        let mut moved: Vec<Option<usize>> = vec![None; old.len()];
        let mut warnings = Vec::new();
        for pad in pads {
            let (mut slot, warning) = Slot::new(file, self.track, pad, self.rate, solo);
            warnings.extend(warning);
            let fits = |o: &Option<Slot>| o.as_ref().is_some_and(|o| slot.follows(o));
            // Its own, if it can, and or else the same patch from a pad that has moved.
            let own = old
                .iter()
                .position(|o| fits(o) && o.as_ref().is_some_and(|o| o.note == slot.note));
            if let Some(index) = own.or_else(|| old.iter().position(fits))
                && let Some(mut was) = old[index].take()
            {
                slot.take(&mut was);
                moved[index] = Some(self.pads.len());
            }
            self.pads.push(slot);
        }
        let fade = CHOKE * self.rate;
        for (index, slot) in old.into_iter().enumerate() {
            let Some(mut slot) = slot else { continue };
            slot.note = GONE;
            slot.release();
            let sounding = match &slot.kind {
                Kind::Sample(_) => self.voices.iter().any(|v| v.pad == index),
                Kind::Tern { audio, .. } => audio.as_ref().is_some_and(|a| !a.asleep()),
                Kind::Silent => false,
            };
            if sounding {
                for voice in self.voices.iter_mut().filter(|v| v.pad == index) {
                    voice.cut_off(fade);
                }
                moved[index] = Some(self.pads.len());
                self.pads.push(slot);
            }
        }
        self.voices.retain_mut(|voice| match moved.get(voice.pad) {
            Some(&Some(to)) => {
                voice.pad = to;
                true
            }
            _ => false,
        });
        warnings
    }

    fn cut_off(&mut self, pad: usize, seconds: f32) {
        let samples = seconds * self.rate;
        for voice in self.voices.iter_mut().filter(|v| v.pad == pad) {
            voice.cut_off(samples);
        }
    }

    fn hit(&mut self, note: u8, velocity: f32, pitch: i32) {
        let Some(index) = self.pads.iter().position(|p| p.note == note) else {
            return;
        };
        let group = self.pads[index].choke;
        if group != 0 {
            for other in 0..self.pads.len() {
                if other != index && self.pads[other].choke == group {
                    self.pads[other].release();
                    self.cut_off(other, CHOKE);
                }
            }
        }
        // A pad that is silent has nothing to turn down slowly.
        if !self.voices.iter().any(|v| v.pad == index) {
            self.pads[index].now = self.pads[index].levels;
        }
        // As a drum machine does: a pad plays one hit at a time.
        self.cut_off(index, RETRIGGER);
        self.pads[index].release();
        match &mut self.pads[index].kind {
            Kind::Sample(shape) => {
                let shape = *shape;
                let data = self.sounds.get(shape.sound);
                let voice = Voice::new(index, shape, data, self.rate, velocity, pitch);
                if self.voices.len() < VOICES {
                    self.voices.push(voice);
                } else if let Some(most_gone) = self
                    .voices
                    .iter_mut()
                    .min_by(|a, b| a.fade().total_cmp(&b.fade()))
                {
                    *most_gone = voice;
                }
            }
            Kind::Tern {
                audio: Some(audio),
                note,
                held,
                ..
            } => {
                let note = note.saturating_add(pitch).clamp(0, 127) as u8;
                audio.play(Event::NoteOn { note, velocity });
                *held = Some(note);
            }
            Kind::Tern { audio: None, .. } | Kind::Silent => {}
        }
    }

    fn synths(&mut self) -> impl Iterator<Item = &mut Audio> {
        self.pads.iter_mut().filter_map(|p| match &mut p.kind {
            Kind::Tern {
                audio: Some(audio), ..
            } => Some(&mut **audio),
            _ => None,
        })
    }
}

impl Source for Drums {
    fn begin(&mut self) {
        self.synths().for_each(Audio::begin);
    }

    fn start(&mut self, note: u8, velocity: f32, pitch: i32) {
        let velocity = if velocity.is_finite() {
            velocity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.hit(note, velocity, pitch);
    }

    fn play(&mut self, event: Event) {
        match event {
            Event::NoteOn { note, velocity } => self.start(note, velocity, 0),
            // A synth lets go. One of our sounds goes on to its own end.
            Event::NoteOff { note } => {
                if let Some(pad) = self.pads.iter_mut().find(|p| p.note == note) {
                    pad.release();
                }
            }
            Event::AllNotesOff => {
                for index in 0..self.pads.len() {
                    self.pads[index].release();
                    self.cut_off(index, CHOKE);
                }
            }
            _ => {}
        }
    }

    fn render(&mut self, [left, right]: [&mut [f32]; 2], transport: &Transport) {
        left.fill(0.0);
        right.fill(0.0);
        let step = 1.0 / (TURN * self.rate);
        let parts = left.chunks_mut(FRAMES).zip(right.chunks_mut(FRAMES));
        for (left, right) in parts {
            let frames = left.len().min(right.len());
            let [one, two] = &mut self.scratch;
            let (one, two) = (&mut one[..frames], &mut two[..frames]);
            for (index, pad) in self.pads.iter_mut().enumerate() {
                let [l, r] = pad.levels;
                let [now_l, now_r] = &mut pad.now;
                match &mut pad.kind {
                    Kind::Tern {
                        audio: Some(audio), ..
                    } => {
                        audio.render([&mut *one, &mut *two], transport);
                        mix(left, one, now_l, l, step);
                        mix(right, two, now_r, r, step);
                    }
                    Kind::Sample(_) => {
                        let mut heard = false;
                        one.fill(0.0);
                        let sounds = &self.sounds;
                        self.voices.retain_mut(|voice| {
                            if voice.pad != index {
                                return true;
                            }
                            heard = true;
                            voice.render(sounds.get(voice.sound()), one)
                        });
                        if heard {
                            mix(left, one, now_l, l, step);
                            mix(right, one, now_r, r, step);
                        }
                    }
                    Kind::Tern { audio: None, .. } | Kind::Silent => {}
                }
            }
        }
    }

    fn end(&mut self) {
        self.synths().for_each(Audio::end);
    }

    fn reset(&mut self) {
        self.voices.clear();
        for pad in &mut self.pads {
            if let Kind::Tern { audio, held, .. } = &mut pad.kind {
                *held = None;
                if let Some(audio) = audio {
                    audio.reset();
                }
            }
        }
    }

    fn set_lean(&mut self, lean: bool) {
        self.lean = lean;
        self.synths().for_each(|audio| audio.set_lean(lean));
    }

    fn asleep(&self) -> bool {
        self.voices.is_empty()
            && self.pads.iter().all(|p| match &p.kind {
                Kind::Tern {
                    audio: Some(audio), ..
                } => audio.asleep(),
                _ => true,
            })
    }

    fn change(&mut self, file: &File, to: &Instrument) -> Vec<String> {
        match to {
            Instrument::Drums { pads } => self.set(file, pads),
            _ => Vec::new(),
        }
    }

    fn pending(&self) -> usize {
        let waiting =
            |p: &&Slot| p.note != GONE && matches!(p.kind, Kind::Tern { audio: None, .. });
        self.pads.iter().filter(waiting).count()
    }

    fn build_next(&mut self) -> Option<Vec<String>> {
        let (rate, lean) = (self.rate, self.lean);
        for pad in self.pads.iter_mut().filter(|p| p.note != GONE) {
            if let Kind::Tern {
                patch,
                audio: audio @ None,
                seed,
                ..
            } = &mut pad.kind
            {
                let (synth, mut made) = synth::seeded(*seed);
                let found = patch.as_ref().map(|text| synth.load(text));
                made.prepare(rate);
                made.set_lean(lean);
                *audio = Some(Box::new(made));
                return Some(match found {
                    Some(Ok(warnings)) => warnings,
                    Some(Err(error)) => vec![error],
                    // Said when the pad was set.
                    None => Vec::new(),
                });
            }
        }
        None
    }
}
