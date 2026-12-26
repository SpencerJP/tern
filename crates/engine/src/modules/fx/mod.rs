//! The effects, one file each. An effect is registered by its line in `effects!` below.
//!
//! IDs read `fx.<id>.<param>`. The first two parameters are always `fx_on` and `fx_mix`, which
//! the rack handles: `process` only makes the fully wet sound.

macro_rules! effects {
    ($($name:ident),* $(,)?) => {
        $(pub mod $name;)*
        /// Every effect. Order does not matter: each says where it goes in a new patch.
        pub static EFFECTS: &[&crate::registry::ModuleDesc] = &[$(&$name::DESC),*];
    };
}

// Alphabetical, one per line.
effects! {
    bitcrush,
    chorus,
    compressor,
    delay,
    distortion,
    eq,
    filter,
    flanger,
    hyper,
    phaser,
    reverb,
}

#[cfg(test)]
mod shared_tests;
#[cfg(test)]
mod testing;
