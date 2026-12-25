//! The VST3 plugin: a thin adapter between the host and the engine.

mod editor;
mod params;
mod product;
mod remote;

use std::sync::Arc;

use nice_plug::prelude::*;
use tern_control::ExtrasReceiver;
use tern_engine::{Engine, Event, Transport, layout};

use editor::TernEditor;
use params::ShellParams;
use remote::{ContextSlot, HostEdit, LazyServer};

pub struct Tern {
    params: Arc<ShellParams>,
    engine: Engine,
    extras: ExtrasReceiver,
    context: ContextSlot,
    server: Option<Arc<LazyServer>>,
}

impl Default for Tern {
    fn default() -> Self {
        let (params, extras) = ShellParams::new();
        Self {
            params: Arc::new(params),
            extras,
            engine: Engine::default(),
            context: ContextSlot::default(),
            server: None,
        }
    }
}

impl Tern {
    /// Real-time safe. The engine's parameters are first in the host's list, in the same order.
    fn send_params(&mut self) {
        for index in 0..layout().params.len() {
            self.engine.set_param(index, self.params.get(index).value());
        }
    }
}

impl Plugin for Tern {
    const NAME: &'static str = product::NAME;
    const VENDOR: &'static str = product::VENDOR;
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;

    type Editor = TernEditor;
    type SysExMessage = ();
    type BackgroundTask = HostEdit;

    fn task_executor(&mut self) -> TaskExecutor<Self> {
        let (params, context) = (self.params.clone(), self.context.clone());
        Box::new(move |edit| remote::apply(edit, &params, &context))
    }

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, executor: AsyncExecutor<Self>) -> Option<TernEditor> {
        let server = LazyServer::new(self.params.clone(), executor, self.context.clone());
        let server = Arc::new(server);
        self.server = Some(server.clone());
        Some(TernEditor::new(server, self.context.clone()))
    }

    fn activate(
        &mut self,
        _layout: &AudioIOLayout,
        config: &BufferConfig,
        _context: &mut impl ActivateContext<Self>,
    ) -> bool {
        // Before preparing, so a restored set starts at its values instead of gliding there.
        self.send_params();
        self.engine.prepare(config.sample_rate);
        // Not the audio thread yet, so the queue can be emptied and everything sent again.
        self.extras.apply(&mut self.engine);
        self.params.extras.resend();
        self.extras.apply(&mut self.engine);
        if let Some(server) = &self.server {
            server.url();
        }
        true
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        self.send_params();
        self.extras.apply(&mut self.engine);
        let host = context.transport();
        let transport = Transport {
            tempo: host.tempo.unwrap_or(120.0) as f32,
            playing: host.playing,
            // Left out, so free LFOs in saved Live sets sound as they always have.
            position: None,
        };

        let [left, right] = buffer.as_slice() else {
            return ProcessStatus::Error("expected a stereo output");
        };
        // Render up to each event, then apply it. Nothing is stored, so nothing can overflow.
        let len = left.len();
        let mut pos = 0;
        while let Some(note) = context.next_event() {
            let end = (note.timing() as usize).clamp(pos, len);
            let out = [&mut left[pos..end], &mut right[pos..end]];
            self.engine.process(out, &[], &transport);
            pos = end;
            let event = match note {
                NoteEvent::NoteOn { key, velocity, .. } => Event::NoteOn {
                    note: key.number_or_middle_c(),
                    velocity,
                },
                NoteEvent::NoteOff { key, .. } | NoteEvent::Choke { key, .. } => {
                    match key.number() {
                        Some(note) => Event::NoteOff { note },
                        None => Event::AllNotesOff,
                    }
                }
                // Control change 1 is the mod wheel.
                NoteEvent::MidiCC { cc: 1, value, .. } => Event::ModWheel { value },
                // The host's 0 to 1 has the wheel's middle at a half.
                NoteEvent::MidiPitchBend { value, .. } => Event::PitchBend {
                    value: value * 2.0 - 1.0,
                },
                NoteEvent::MidiChannelPressure { pressure, .. } => {
                    Event::Aftertouch { value: pressure }
                }
                _ => continue,
            };
            self.engine.handle(event);
        }
        let out = [&mut left[pos..], &mut right[pos..]];
        self.engine.process(out, &[], &transport);
        self.extras.publish(&self.engine);
        ProcessStatus::KeepAlive
    }
}

impl Vst3Plugin for Tern {
    const VST3_CLASS_ID: [u8; 16] = product::CLASS_ID;
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth];
}

nice_export_vst3!(Tern);
