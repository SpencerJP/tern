//! What a module implements. Calls happen once per chunk per voice, never per sample.

/// The longest stretch of samples processed in one go. Chunks also end at every note event.
pub const CHUNK: usize = 32;

/// One module slot's parameter values for the current chunk, in the order of its descriptions.
#[derive(Debug, Clone, Copy)]
pub struct ParamBlock<'a> {
    pub(crate) start: &'a [f32],
    pub(crate) end: &'a [f32],
}

impl ParamBlock<'_> {
    /// The value at the end of the chunk.
    pub fn get(&self, index: usize) -> f32 {
        self.end[index]
    }

    /// Values at the start and end of the chunk, for interpolating without zipper noise.
    pub fn ramp(&self, index: usize) -> (f32, f32) {
        (self.start[index], self.end[index])
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BlockCtx {
    pub sample_rate: f32,
    /// The voice's MIDI note.
    pub note: f32,
}

/// Per-voice sound source. It writes mono at full level; the engine applies level and pan.
pub trait Oscillator: Send {
    /// `phase` is in 0..1 cycles.
    fn reset(&mut self, phase: f32);
    fn process(&mut self, out: &mut [f32], params: ParamBlock, cx: &BlockCtx);
}

/// Per-voice control signal in 0..1.
pub trait ModSource: Send {
    fn prepare(&mut self, sample_rate: f32);
    fn reset(&mut self);
    /// Restarts from the current level, so retriggering does not click.
    fn note_on(&mut self);
    fn note_off(&mut self);
    fn process(&mut self, out: &mut [f32], params: ParamBlock);
    fn is_finished(&self) -> bool;
}
