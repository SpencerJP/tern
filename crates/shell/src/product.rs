//! Everything that names the product. "Tern" is a codename: rename it here.

pub const DEV: bool = cfg!(feature = "dev");
pub const NAME: &str = if DEV { "Tern Dev" } else { "Tern" };
pub const VENDOR: &str = "Tern";

/// Permanent. Live finds the plugin in saved sets by this ID.
pub const CLASS_ID: [u8; 16] = if DEV {
    *b"TernWavetableDev"
} else {
    *b"TernWavetableSyn"
};

pub const VITE_PORT: &str = env!("TERN_VITE_PORT");
pub const BRANCH: &str = env!("TERN_BRANCH");
pub const COMMIT: &str = env!("TERN_COMMIT");
pub const WORKTREE: &str = env!("TERN_WORKTREE");
