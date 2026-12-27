//! A drum track's instrument: a sound of ours or a synth on each pad, mixed into one.

mod sounds;
mod voice;

use std::sync::Arc;

use tern_engine::{Event, Transport};
use tern_session::synth::{self, Audio};
use tern_song::{File, Id, Pad, PadSource};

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

enum Kind {
    Sample(Shape),
    Tern {
        audio: Box<Audio>,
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
    /// The gain on the left and on the right.
    levels: [f32; 2],
    kind: Kind,
}

impl Slot {
    /// Lets go of its synth's note.
    fn release(&mut self) {
        if let Kind::Tern { audio, held, .. } = &mut self.kind
            && let Some(note) = held.take()
        {
            audio.play(Event::NoteOff { note });
        }
    }
}

pub struct Drums {
    rate: f32,
    sounds: Arc<Sounds>,
    pads: Vec<Slot>,
    /// Never longer than `VOICES`, and never grown past what is reserved for it.
    voices: Vec<Voice>,
    /// What one pad makes, before its levels.
    scratch: [Box<[f32]>; 2],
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

/// The synth of a pad, with its patch, and what will not sound as it should.
fn synth(file: &File, key: &str, seed: u64, rate: f32) -> (Box<Audio>, Vec<String>) {
    let (synth, mut audio) = synth::seeded(seed);
    let found = match patch(file, key) {
        Some(text) => synth.load(&text),
        None => Err(format!("there is no patch \"{key}\"")),
    };
    audio.prepare(rate);
    (Box::new(audio), found.unwrap_or_else(|e| vec![e]))
}

impl Drums {
    /// The kit of one track, and what will not sound as it should. `sounds` must be made for
    /// `rate`.
    pub fn new(
        file: &File,
        track: Id,
        pads: &[Pad],
        rate: f32,
        sounds: Arc<Sounds>,
    ) -> (Self, Vec<String>) {
        let solo = pads.iter().any(|p| p.solo);
        let mut warnings = Vec::new();
        let slots = pads.iter().map(|pad| {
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
                        warnings.push(format!("there is no sound \"{sound}\""));
                        Kind::Silent
                    }
                },
                PadSource::Tern {
                    patch, note, tune, ..
                } => {
                    let seed = u64::from(track) << 8 | u64::from(pad.note);
                    let (audio, found) = synth(file, patch, seed, rate);
                    warnings.extend(found);
                    Kind::Tern {
                        audio,
                        note: i32::from(*note) + i32::from(*tune),
                        held: None,
                    }
                }
                // The song has said so.
                PadSource::Unknown(_) => Kind::Silent,
            };
            Slot {
                note: pad.note,
                choke: pad.choke,
                levels: levels(pad, solo),
                kind,
            }
        });
        let drums = Self {
            rate,
            pads: slots.collect(),
            sounds,
            voices: Vec::with_capacity(VOICES),
            scratch: [vec![0.0; FRAMES].into(), vec![0.0; FRAMES].into()],
        };
        (drums, warnings)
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
            Kind::Tern { audio, note, held } => {
                let note = note.saturating_add(pitch).clamp(0, 127) as u8;
                audio.play(Event::NoteOn { note, velocity });
                *held = Some(note);
            }
            Kind::Silent => {}
        }
    }

    fn synths(&mut self) -> impl Iterator<Item = &mut Audio> {
        self.pads.iter_mut().filter_map(|p| match &mut p.kind {
            Kind::Tern { audio, .. } => Some(&mut **audio),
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
        let parts = left.chunks_mut(FRAMES).zip(right.chunks_mut(FRAMES));
        for (left, right) in parts {
            let frames = left.len().min(right.len());
            let [one, two] = &mut self.scratch;
            let (one, two) = (&mut one[..frames], &mut two[..frames]);
            for (index, pad) in self.pads.iter_mut().enumerate() {
                let [l, r] = pad.levels;
                match &mut pad.kind {
                    Kind::Tern { audio, .. } => {
                        audio.render([&mut *one, &mut *two], transport);
                        left.iter_mut().zip(&*one).for_each(|(o, s)| *o += s * l);
                        right.iter_mut().zip(&*two).for_each(|(o, s)| *o += s * r);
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
                            left.iter_mut().zip(&*one).for_each(|(o, s)| *o += s * l);
                            right.iter_mut().zip(&*one).for_each(|(o, s)| *o += s * r);
                        }
                    }
                    Kind::Silent => {}
                }
            }
        }
    }

    fn end(&mut self) {
        self.synths().for_each(Audio::end);
    }

    fn asleep(&self) -> bool {
        self.voices.is_empty()
            && self.pads.iter().all(|p| match &p.kind {
                Kind::Tern { audio, .. } => audio.asleep(),
                _ => true,
            })
    }
}
