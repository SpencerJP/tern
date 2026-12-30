//! A synth with no DAW around it, as the dev server and the web page run it: parameters as
//! atomics and notes through a queue, shared with the audio thread.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicU32, AtomicU64, Ordering},
};

use rtrb::{Consumer, Producer, RingBuffer};
use tern_engine::{Engine, EngineConfig, Event, Patch, Transport, layout};
use tern_protocol::ParamInfo;

use crate::{Extras, ExtrasReceiver, Target, capture, extras, param_info};

/// Notes waiting for the next audio block.
const QUEUE: usize = 1024;
/// The most frames handed to the engine at once.
const FRAMES: usize = 1024;

/// Everything outside the audio thread talks to this.
pub struct Synth {
    /// Real values as `f32` bits, in `layout()` order.
    values: Vec<AtomicU32>,
    /// Goes up after each change to them.
    changes: AtomicU64,
    name: Mutex<String>,
    /// The queue has one writer end, shared by the server and MIDI threads.
    notes: Mutex<Producer<Event>>,
    extras: Extras,
}

/// The audio thread's side. Never locks or allocates.
pub struct Audio {
    engine: Engine,
    store: Arc<Synth>,
    notes: Consumer<Event>,
    extras: ExtrasReceiver,
    left: Vec<f32>,
    right: Vec<f32>,
    /// By parameter: whether `automate` has it, and not the store.
    automated: Vec<bool>,
    /// The store's `changes` when all of it was last taken in, if nothing else has moved since.
    sent: Option<u64>,
}

pub fn new() -> (Arc<Synth>, Audio) {
    seeded(EngineConfig::default().seed)
}

/// Synths that play together need different seeds, or their random phases would match.
pub fn seeded(seed: u64) -> (Arc<Synth>, Audio) {
    let (producer, consumer) = RingBuffer::new(QUEUE);
    let (extras, receiver) = extras();
    let store = Arc::new(Synth {
        extras,
        values: layout()
            .defaults()
            .iter()
            .map(|v| AtomicU32::new(v.to_bits()))
            .collect(),
        changes: AtomicU64::new(0),
        name: Mutex::new("Init".into()),
        notes: Mutex::new(producer),
    });
    let audio = Audio {
        engine: Engine::new(EngineConfig { seed }),
        store: store.clone(),
        notes: consumer,
        extras: receiver,
        left: vec![0.0; FRAMES],
        right: vec![0.0; FRAMES],
        automated: vec![false; layout().params.len()],
        sent: None,
    };
    (store, audio)
}

impl Synth {
    fn get(&self, index: usize) -> f32 {
        f32::from_bits(self.values[index].load(Ordering::Relaxed))
    }

    fn put(&self, index: usize, value: f32) {
        self.values[index].store(value.to_bits(), Ordering::Relaxed);
        // Whoever sees this sees the value too.
        self.changes.fetch_add(1, Ordering::Release);
    }

    pub fn play(&self, event: Event) {
        let mut notes = self.notes.lock().unwrap_or_else(PoisonError::into_inner);
        // Full only if audio has stopped, and then nothing can be heard anyway.
        let _ = notes.push(event);
    }

    pub fn patch_json(&self) -> String {
        capture(self, &self.patch_name()).to_json()
    }

    /// Returns a warning for each thing in the patch that could not be used.
    pub fn load(&self, text: &str) -> Result<Vec<String>, String> {
        let (patch, mut warnings) = Patch::parse(text).map_err(|e| e.to_string())?;
        let (values, more) = patch.values();
        warnings.extend(more);
        for (index, value) in values.iter().enumerate() {
            self.put(index, *value);
        }
        self.rename(&patch.name);
        let (found, more) = patch.tables();
        warnings.extend(more);
        let (sample, more) = patch.sample();
        warnings.extend(more);
        let (routes, more) = patch.routes();
        warnings.extend(more);
        let (lfos, more) = patch.lfos();
        warnings.extend(more);
        let tables = found.into_iter().collect();
        let (order, more) = patch.fx_order();
        warnings.extend(more);
        warnings.extend(self.extras.replace(tables, sample, routes, lfos, order));
        // The patch and the extras warn about the same things.
        warnings.dedup();
        Ok(warnings)
    }
}

impl Target for Synth {
    fn params(&self) -> Vec<ParamInfo> {
        let params = layout().params.iter().enumerate();
        params.map(|(i, p)| param_info(p, self.get(i))).collect()
    }

    fn value(&self, id: &str) -> Option<f32> {
        layout().index_of(id).map(|i| self.get(i))
    }

    fn set(&self, id: &str, value: f32) -> Result<Option<String>, String> {
        let index = layout()
            .index_of(id)
            .ok_or_else(|| format!("unknown param \"{id}\""))?;
        let range = layout().params[index].desc.range;
        let (min, max) = (range.min(), range.max());
        if !(min..=max).contains(&value) {
            return Err(format!("{id} must be between {min} and {max}"));
        }
        self.put(index, range.clamp(value));
        Ok(None)
    }

    // There is no host to record the gesture.
    fn gesture(&self, _: &str, _: bool) -> Result<(), String> {
        Ok(())
    }

    fn patch_name(&self) -> String {
        let name = self.name.lock();
        name.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn rename(&self, name: &str) {
        let held = self.name.lock();
        *held.unwrap_or_else(PoisonError::into_inner) = name.to_owned();
    }

    fn extras(&self) -> Option<&Extras> {
        Some(&self.extras)
    }

    fn note(&self, note: u8, velocity: Option<f32>) -> Result<(), String> {
        self.play(match velocity {
            Some(velocity) => Event::NoteOn { note, velocity },
            None => Event::NoteOff { note },
        });
        Ok(())
    }

    fn control(&self, event: Event) -> Result<(), String> {
        self.play(event);
        Ok(())
    }
}

impl Audio {
    fn send_params(&mut self) {
        let changes = Some(self.store.changes.load(Ordering::Acquire));
        if std::mem::replace(&mut self.sent, changes) == changes {
            return;
        }
        for (index, automated) in self.automated.iter().enumerate() {
            if !automated {
                self.engine.set_param(index, self.store.get(index));
            }
        }
    }

    /// Takes a parameter from the store and moves it to a value, in real units, in exactly this
    /// many samples, or at once for 0. What the store has for it waits until `release`. Real-time
    /// safe, as is that.
    pub fn automate(&mut self, index: usize, value: f32, samples: u32) {
        if let Some(automated) = self.automated.get_mut(index) {
            *automated = true;
            self.engine.glide_param(index, value, samples);
        }
    }

    /// Gives a parameter back to the store, from the next `begin`.
    pub fn release(&mut self, index: usize) {
        if let Some(automated) = self.automated.get_mut(index) {
            *automated = false;
            self.sent = None;
        }
    }

    /// See `Engine::set_lean`. Real-time safe.
    pub fn set_lean(&mut self, lean: bool) {
        self.engine.set_lean(lean);
    }

    /// Silences it at once, tails and all. Real-time safe.
    pub fn reset(&mut self) {
        self.engine.reset();
    }

    /// Whether something of a patch that was loaded is still being unpacked elsewhere. Until then it
    /// sounds as it did. Real-time safe.
    pub fn held(&self) -> bool {
        self.extras.held()
    }

    /// Call once, before the first `fill`.
    pub fn prepare(&mut self, sample_rate: f32) {
        self.send_params();
        self.engine.prepare(sample_rate);
        self.extras.apply(&mut self.engine);
    }

    /// Starts a block: takes in what has been changed and played since the last one. Then come
    /// any number of `play` and `render`, and one `end`. Real-time safe, as they all are.
    pub fn begin(&mut self) {
        if !self.extras.held() {
            self.send_params();
            self.extras.apply(&mut self.engine);
        }
        while let Ok(event) = self.notes.pop() {
            self.engine.handle(event);
        }
    }

    /// Acts on a note or controller at the point rendered up to.
    pub fn play(&mut self, event: Event) {
        self.engine.handle(event);
    }

    /// The next part of the block, of any length.
    pub fn render(&mut self, out: [&mut [f32]; 2], transport: &Transport) {
        self.engine.process(out, &[], transport);
    }

    /// Ends a block: shows clients where modulation has everything.
    pub fn end(&mut self) {
        self.extras.publish(&self.engine);
    }

    /// Whether it is silent and will stay so until a note starts.
    pub fn asleep(&self) -> bool {
        self.engine.asleep()
    }

    /// A whole block with no song: fills an interleaved buffer, turning each sample into the
    /// output's kind with `to`.
    pub fn fill_with<T: Copy>(&mut self, out: &mut [T], channels: usize, to: impl Fn(f32) -> T) {
        self.begin();
        let channels = channels.max(1);
        for part in out.chunks_mut(FRAMES * channels) {
            let frames = part.len() / channels;
            let (left, right) = (&mut self.left[..frames], &mut self.right[..frames]);
            self.engine
                .process([&mut *left, &mut *right], &[], &Transport::default());
            for (i, frame) in part.chunks_exact_mut(channels).enumerate() {
                if let [only] = frame {
                    *only = to((left[i] + right[i]) / 2.0);
                    continue;
                }
                // The first two channels are the speakers; any others stay silent.
                for (channel, sample) in frame.iter_mut().enumerate() {
                    let value = [left[i], right[i]].get(channel).copied().unwrap_or(0.0);
                    *sample = to(value);
                }
            }
        }
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use tern_engine::{TableData, UserSample, UserTable};

    use super::*;

    impl Audio {
        fn fill(&mut self, out: &mut [f32], channels: usize) {
            self.fill_with(out, channels, |sample| sample);
        }
    }

    fn peak(out: &[f32]) -> f32 {
        out.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    #[test]
    fn notes_and_settings_reach_the_audio() {
        let (store, mut audio) = new();
        audio.prepare(48_000.0);
        let mut out = vec![0.0f32; 6000];
        audio.fill(&mut out, 2);
        assert_eq!(peak(&out), 0.0);

        store.note(69, Some(1.0)).unwrap();
        audio.fill(&mut out, 2);
        let loud = peak(&out);
        assert!(loud > 0.01);

        store.set("master.gain", -60.0).unwrap();
        audio.fill(&mut out, 2);
        audio.fill(&mut out, 2);
        assert!(peak(&out) < loud / 100.0);

        store.set("master.gain", 0.0).unwrap();
        store.note(69, None).unwrap();
        audio.fill(&mut out, 2);
        audio.fill(&mut out, 2);
        assert_eq!(peak(&out), 0.0);
    }

    #[test]
    fn a_change_arrives_whenever_it_comes_and_only_then_are_all_looked_at() {
        let (store, mut audio) = new();
        store.set("master.gain", -20.0).unwrap();
        audio.prepare(48_000.0);
        let gain = layout().index_of("master.gain").unwrap();
        let mut out = vec![0.0f32; 6000];
        let mut loud = |audio: &mut Audio| {
            audio.fill(&mut out, 2);
            audio.fill(&mut out, 2);
            peak(&out)
        };
        store.note(69, Some(1.0)).unwrap();
        let first = loud(&mut audio);
        let sent = audio.sent;
        assert!(first > 0.001 && sent.is_some());
        loud(&mut audio);
        assert_eq!(audio.sent, sent);
        // One set while automation has the parameter is there once that lets go, and so is one
        // that was set long before.
        audio.automate(gain, -60.0, 0);
        assert!(loud(&mut audio) < first / 50.0);
        audio.release(gain);
        assert!((loud(&mut audio) / first - 1.0).abs() < 0.1);
        audio.automate(gain, -60.0, 0);
        store.set("master.gain", 0.0).unwrap();
        assert!(loud(&mut audio) < first / 50.0);
        audio.release(gain);
        assert!(loud(&mut audio) > first * 5.0);
        // A whole patch, too.
        store
            .load(r#"{"format":1,"params":{"master.gain":-60}}"#)
            .unwrap();
        loud(&mut audio);
        assert!(loud(&mut audio) < first / 50.0);
    }

    #[test]
    fn a_note_inside_a_block_starts_on_its_sample() {
        let (_store, mut audio) = new();
        audio.prepare(48_000.0);
        let (mut left, mut right) = ([0.0f32; 128], [0.0f32; 128]);
        let transport = Transport::default();
        audio.begin();
        audio.render([&mut left[..45], &mut right[..45]], &transport);
        audio.play(Event::NoteOn {
            note: 69,
            velocity: 1.0,
        });
        audio.render([&mut left[45..], &mut right[45..]], &transport);
        audio.end();
        assert!(left[..45].iter().all(|s| *s == 0.0));
        assert!(left[45..50].iter().any(|s| *s != 0.0));
    }

    #[test]
    fn an_automated_parameter_ignores_the_store_until_it_is_given_back() {
        let (store, mut audio) = new();
        audio.prepare(48_000.0);
        store.note(69, Some(1.0)).unwrap();
        let mut out = vec![0.0f32; 4096];
        audio.fill(&mut out, 2);
        let loud = peak(&out);
        let gain = layout().index_of("master.gain").unwrap();
        audio.automate(gain, -60.0, 32);
        store.set("master.gain", 0.0).unwrap();
        audio.fill(&mut out, 2);
        audio.fill(&mut out, 2);
        assert!(peak(&out) < loud / 100.0);
        audio.release(gain);
        audio.fill(&mut out, 2);
        audio.fill(&mut out, 2);
        assert!(peak(&out) > loud / 2.0);
        // One that does not exist changes nothing.
        audio.automate(usize::MAX, 1.0, 0);
        audio.release(usize::MAX);
    }

    #[test]
    fn synths_with_different_seeds_do_not_sound_alike() {
        let play = |seed: u64| {
            let (store, mut audio) = seeded(seed);
            store.set("osc1.random", 100.0).unwrap();
            audio.prepare(48_000.0);
            store.note(60, Some(1.0)).unwrap();
            let mut out = vec![0.0f32; 2000];
            audio.fill(&mut out, 2);
            out
        };
        assert_eq!(play(1), play(1));
        assert_ne!(play(1), play(2));
    }

    #[test]
    fn the_pitch_wheel_bends_a_held_note() {
        let play = |bend: f32| {
            let (store, mut audio) = new();
            audio.prepare(48_000.0);
            store.note(60, Some(1.0)).unwrap();
            store.control(Event::PitchBend { value: bend }).unwrap();
            let mut out = vec![0.0f32; 6000];
            audio.fill(&mut out, 2);
            out
        };
        assert_ne!(play(0.0), play(1.0));
    }

    #[test]
    fn any_channel_count_is_filled() {
        let (store, mut audio) = new();
        audio.prepare(48_000.0);
        store.note(60, Some(1.0)).unwrap();
        for channels in [1, 2, 6] {
            let mut out = vec![9.0f32; 600 * channels];
            audio.fill(&mut out, channels);
            assert!(out.iter().all(|s| s.abs() < 1.0), "{channels}");
        }
    }

    #[test]
    fn an_imported_wavetable_plays_and_survives_a_restart() {
        let (store, mut audio) = new();
        audio.prepare(48_000.0);
        let table = UserTable::from_samples("mine", &[0.0, 1.0, 0.0, -1.0]).unwrap();
        store.extras.load_table(0, Some(table.clone())).unwrap();
        store.set("osc1.type", 2.0).unwrap();
        store.note(60, Some(1.0)).unwrap();
        let mut out = vec![0.0f32; 6000];
        audio.fill(&mut out, 2);
        assert!(peak(&out) > 0.01);

        let (again, _audio) = new();
        assert!(again.load(&store.patch_json()).unwrap().is_empty());
        assert_eq!(again.extras.tables().get(&0).map(|t| &**t), Some(&table));
        // Opening a patch without one takes it away.
        again.load(r#"{"format":1}"#).unwrap();
        assert!(again.extras.tables().is_empty());
    }

    #[test]
    fn a_table_built_elsewhere_arrives_together_with_its_settings() {
        let (store, mut audio) = new();
        store.extras.build_elsewhere();
        audio.prepare(48_000.0);
        store.note(60, Some(1.0)).unwrap();
        let mut out = vec![0.0f32; 6000];
        audio.fill(&mut out, 2);
        let before = peak(&out);

        let wave = [0.0, 1.0, 0.0, -1.0];
        let first = UserTable::from_samples("first", &wave).unwrap();
        let second = UserTable::from_samples("second", &wave).unwrap();
        store.extras.load_table(0, Some(first)).unwrap();
        store.set("osc1.type", 2.0).unwrap();
        store.set("master.gain", -60.0).unwrap();
        let (old, _) = store.extras.next_job().unwrap();
        assert!(store.extras.next_job().is_none() && store.extras.picture(0).is_none());
        store.extras.load_table(0, Some(second)).unwrap();
        let (id, job) = store.extras.next_job().unwrap();
        // One that is no longer wanted changes nothing.
        store
            .extras
            .finish(old, TableData::Whole(Vec::new()))
            .unwrap();
        assert!(store.extras.waiting());
        audio.fill(&mut out, 2);
        assert!(peak(&out) > before * 0.5, "it plays on as it was");

        store.extras.finish(id, job.run().unwrap()).unwrap();
        assert!(!store.extras.waiting() && store.extras.picture(0).is_some());
        audio.fill(&mut out, 2);
        audio.fill(&mut out, 2);
        assert!(peak(&out) > 0.0 && peak(&out) < before / 100.0);
        assert_eq!(store.extras.tables()[&0].name, "second");
    }

    #[test]
    fn a_table_that_cannot_be_built_elsewhere_is_built_here_or_dropped() {
        let (store, mut audio) = new();
        let extras = &store.extras;
        extras.build_elsewhere();
        audio.prepare(48_000.0);
        let good = UserTable::from_samples("good", &[0.0, 1.0, 0.0, -1.0]).unwrap();
        let bad = UserTable {
            data: "?".into(),
            ..good.clone()
        };
        extras.load_table(0, Some(bad.clone())).unwrap();
        let (id, _) = extras.next_job().unwrap();
        assert!(extras.finish(id, TableData::Whole(Vec::new())).is_err());
        assert!(!extras.waiting() && extras.tables().is_empty());

        extras.load_table(0, Some(good)).unwrap();
        extras.load_table(1, Some(bad)).unwrap();
        assert_eq!(extras.build_here().len(), 1);
        assert!(!extras.waiting() && extras.picture(0).is_some());
        assert_eq!(extras.tables().len(), 1);
        // Taking one away needs no building, so it does not wait.
        extras.build_elsewhere();
        extras.load_table(0, None).unwrap();
        assert!(!extras.waiting());
    }

    #[test]
    fn what_was_there_before_is_shared_not_copied() {
        let (store, _audio) = new();
        let table = UserTable::from_samples("mine", &[0.0, 1.0, 0.0, -1.0]).unwrap();
        store.extras.load_table(0, Some(table)).unwrap();
        let before = store.extras.contents();
        let held = store.extras.tables();
        store.extras.load_table(0, None).unwrap();
        assert!(store.extras.contents() != before);
        assert!(store.extras.put_back(before.clone()).is_empty());
        assert!(store.extras.contents() == before);
        assert!(Arc::ptr_eq(&store.extras.tables()[&0], &held[&0]));
    }

    #[test]
    fn a_recording_unpacked_elsewhere_sounds_as_one_unpacked_here() {
        let play = |elsewhere: bool| {
            let (store, mut audio) = new();
            if elsewhere {
                store.extras.build_elsewhere();
            }
            audio.prepare(48_000.0);
            let left: Vec<f32> = (0..4000).map(|i| (i as f32 * 0.05).sin()).collect();
            let right: Vec<f32> = (0..4000).map(|i| (i as f32 * 0.09).sin()).collect();
            let hit = UserSample::from_channels("hit", 44_100, &left, &right).unwrap();
            store.extras.load_sample(Some(hit)).unwrap();
            store.set("osc1.on", 0.0).unwrap();
            store.set("noise.on", 1.0).unwrap();
            let sampled = store.params().into_iter().find(|p| p.id == "noise.type");
            store.set("noise.type", sampled.unwrap().max).unwrap();
            while let Some((id, job)) = store.extras.next_job() {
                assert!(store.extras.waiting());
                store.extras.finish(id, job.run().unwrap()).unwrap();
            }
            assert!(!store.extras.waiting());
            store.note(60, Some(1.0)).unwrap();
            let mut out = vec![0.0f32; 6000];
            audio.fill(&mut out, 2);
            out
        };
        assert!(peak(&play(true)) > 0.01);
        assert_eq!(play(true), play(false));

        let (store, _audio) = new();
        store.extras.build_elsewhere();
        let hit = UserSample::from_channels("hit", 44_100, &[0.5; 8], &[0.5; 8]).unwrap();
        store.extras.load_sample(Some(hit)).unwrap();
        let (id, _) = store.extras.next_job().unwrap();
        assert!(
            store
                .extras
                .finish(id, TableData::Whole(Vec::new()))
                .is_err()
        );
        assert!(!store.extras.waiting() && store.extras.sample().is_none());
    }

    #[test]
    fn a_patch_survives_a_restart() {
        let (store, _audio) = new();
        store.set("osc2.on", 1.0).unwrap();
        store.set("env1.release", 0.5).unwrap();
        store.rename("Kept");
        assert!(store.set("env1.release", 99.0).is_err());

        let (again, _audio) = new();
        assert!(again.load(&store.patch_json()).unwrap().is_empty());
        assert_eq!(again.value("osc2.on"), Some(1.0));
        assert_eq!(again.value("env1.release"), Some(0.5));
        assert_eq!(again.patch_name(), "Kept");
    }
}
