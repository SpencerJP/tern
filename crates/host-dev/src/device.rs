//! The computer's sound output and MIDI keyboards.

use std::sync::Arc;

use cpal::{
    FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use midir::{MidiInput, MidiInputConnection};
use tern_engine::Event;

use crate::{Audio, Fill as _, Store};

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    mut audio: Audio,
    mute: bool,
) -> Result<Stream, cpal::Error> {
    let channels = usize::from(config.channels);
    device.build_output_stream(
        config,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
            audio.fill(out, channels);
            if mute {
                out.fill(T::EQUILIBRIUM);
            }
        },
        |e| eprintln!("audio: {e}"),
        None,
    )
}

/// Plays until the returned stream is dropped. Muted, it still runs the engine.
pub fn output(mut audio: Audio, mute: bool) -> Result<Stream, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no output device")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    audio.prepare(config.sample_rate as f32);
    let built = match format {
        SampleFormat::F32 => stream::<f32>(&device, config, audio, mute),
        SampleFormat::I16 => stream::<i16>(&device, config, audio, mute),
        SampleFormat::I32 => stream::<i32>(&device, config, audio, mute),
        other => return Err(format!("unsupported sample format {other}")),
    };
    let stream = built.map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    println!(
        "audio {} Hz{}",
        config.sample_rate,
        if mute { ", muted" } else { "" }
    );
    Ok(stream)
}

/// Notes, "all notes off", the mod wheel and channel pressure. Everything else is ignored.
fn event(message: &[u8]) -> Option<Event> {
    match *message {
        [status, note, velocity] if status & 0xF0 == 0x90 && velocity > 0 => Some(Event::NoteOn {
            note: note & 0x7F,
            velocity: f32::from(velocity & 0x7F) / 127.0,
        }),
        [status, note, _] if matches!(status & 0xF0, 0x80 | 0x90) => {
            Some(Event::NoteOff { note: note & 0x7F })
        }
        [status, 120 | 123, _] if status & 0xF0 == 0xB0 => Some(Event::AllNotesOff),
        [status, 1, value] if status & 0xF0 == 0xB0 => Some(Event::ModWheel {
            value: f32::from(value & 0x7F) / 127.0,
        }),
        [status, low, high] if status & 0xF0 == 0xE0 => {
            let position = i32::from(low & 0x7F) | i32::from(high & 0x7F) << 7;
            // The two sides of the middle differ by one step, so each is scaled to reach 1.
            let from_middle = position - 0x2000;
            let most = if from_middle < 0 { 8192.0 } else { 8191.0 };
            Some(Event::PitchBend {
                value: from_middle as f32 / most,
            })
        }
        [status, pressure] if status & 0xF0 == 0xD0 => Some(Event::Aftertouch {
            value: f32::from(pressure & 0x7F) / 127.0,
        }),
        _ => None,
    }
}

/// Listens to every MIDI input there is now. A port another program holds is skipped.
pub fn midi(store: &Arc<Store>) -> Vec<MidiInputConnection<()>> {
    let Ok(ports) = MidiInput::new("tern").map(|input| input.ports()) else {
        return Vec::new();
    };
    ports
        .iter()
        .filter_map(|port| {
            let input = MidiInput::new("tern").ok()?;
            let name = input.port_name(port).unwrap_or_else(|_| "unnamed".into());
            let store = store.clone();
            let handle = move |_, message: &[u8], _: &mut ()| {
                if let Some(event) = event(message) {
                    store.play(event);
                }
            };
            match input.connect(port, "tern", handle, ()) {
                Ok(connection) => {
                    println!("midi input: {name}");
                    Some(connection)
                }
                Err(_) => {
                    eprintln!("warning: MIDI input {name} is in use");
                    None
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_messages_become_notes() {
        assert!(matches!(
            event(&[0x93, 60, 127]),
            Some(Event::NoteOn { note: 60, velocity }) if velocity == 1.0
        ));
        for off in [[0x80, 60, 64], [0x90, 60, 0]] {
            assert!(matches!(event(&off), Some(Event::NoteOff { note: 60 })));
        }
        assert!(matches!(event(&[0xB0, 123, 0]), Some(Event::AllNotesOff)));
        assert!(matches!(
            event(&[0xB0, 1, 127]),
            Some(Event::ModWheel { value }) if value == 1.0
        ));
        assert!(matches!(event(&[0xD0, 0]), Some(Event::Aftertouch { value }) if value == 0.0));
        // The wheel sends 14 bits, low ones first, with 0x2000 in the middle.
        for (message, bend) in [
            ([0xE0, 0, 64], 0.0),
            ([0xE0, 0, 0], -1.0),
            ([0xE0, 127, 127], 1.0),
        ] {
            assert!(matches!(
                event(&message),
                Some(Event::PitchBend { value }) if (value - bend).abs() < 0.001
            ));
        }
        for ignored in [&[0xB0, 7, 64][..], &[0xF8], &[]] {
            assert!(event(ignored).is_none());
        }
    }
}
