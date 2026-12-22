//! Very small numbers ("denormals") make the CPU many times slower, typically in decaying tails.

/// Makes the CPU treat denormals as zero until dropped. Restores the previous state, because the
/// thread belongs to the host.
pub struct FlushToZero {
    #[cfg(target_arch = "x86_64")]
    saved: u32,
}

/// Flush-to-zero and denormals-are-zero.
#[cfg(target_arch = "x86_64")]
const FLAGS: u32 = 0x8040;

#[cfg(target_arch = "x86_64")]
fn read() -> u32 {
    let mut value = 0u32;
    // SAFETY: stores the SSE control register into `value`.
    unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &mut value, options(nostack)) };
    value
}

#[cfg(target_arch = "x86_64")]
fn write(value: u32) {
    // SAFETY: loads a value that `read` returned, with at most the two flags added.
    unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &value, options(nostack)) };
}

impl FlushToZero {
    #[cfg(target_arch = "x86_64")]
    pub fn enable() -> Self {
        let saved = read();
        write(saved | FLAGS);
        Self { saved }
    }

    #[cfg(not(target_arch = "x86_64"))]
    pub fn enable() -> Self {
        Self {}
    }
}

#[cfg(target_arch = "x86_64")]
impl Drop for FlushToZero {
    fn drop(&mut self) {
        write(self.saved);
    }
}
