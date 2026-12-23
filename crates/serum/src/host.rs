//! Loads Serum the way a DAW would and reads every knob as Serum shows it.

use std::path::Path;

use tern_test_host::plugin::{Instance, Library, Result, note_off, render};

use crate::{Knobs, map::Knob};

/// Where Serum 1 installs its VST3.
pub const DEFAULT_PATH: &str =
    r"C:\Program Files\Common Files\VST3\Serum.vst3\Contents\x86_64-win\Serum.vst3";

/// Serum's own parameters come first; after them are stand-ins for MIDI controllers.
const REAL: usize = 600;

pub struct Serum {
    instance: Option<Instance>,
    // Declared after the instance, so the DLL outlives it.
    _library: Library,
}

impl Serum {
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            let shown = path.display();
            return Err(format!(
                "Serum was not found at {shown}. Importing needs Serum 1 installed; \
                 give its place with --serum"
            ));
        }
        let library = Library::load(path)?;
        let instance = library.instantiate()?;
        instance.activate()?;
        Ok(Self {
            instance: Some(instance),
            _library: library,
        })
    }

    /// The knobs after loading a whole `.fxp` file.
    pub fn knobs(&self, preset: &[u8]) -> Result<Knobs> {
        let instance = self.instance.as_ref().ok_or("Serum is closed")?;
        instance.restore(preset)?;
        // Serum applies a new state while processing.
        // SAFETY: activated above, and only this thread processes it.
        unsafe { render(&instance.processor, vec![note_off(0, 60)], None)? };
        let knobs = instance.params().into_iter().take(REAL);
        Ok(Knobs(
            knobs
                .map(|(id, name)| {
                    let value = instance.value(id);
                    Knob {
                        name,
                        value: value as f32,
                        shown: instance.shown(id, value),
                    }
                })
                .collect(),
        ))
    }
}

impl Drop for Serum {
    fn drop(&mut self) {
        if let Some(instance) = self.instance.take() {
            // Nothing useful can be done if Serum refuses to close.
            let _ = instance.terminate();
        }
    }
}
