//! The parts of the test host that other tools use to run a VST3, such as the preset importer.

#[cfg(windows)]
pub mod com;
#[cfg(windows)]
pub mod plugin;
