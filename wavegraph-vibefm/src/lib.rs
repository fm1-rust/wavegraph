//! Native VIBE FM instrument. The SDK calls into Rust for sound, controls and drawing.
#![no_std]

#[cfg(target_arch = "wasm32")]
mod abi;
#[cfg_attr(
    not(target_arch = "wasm32"),
    allow(dead_code, reason = "Called by the VIBE callbacks on Wasm")
)]
mod instrument;
#[cfg_attr(
    not(target_arch = "wasm32"),
    allow(dead_code, reason = "Called by the VIBE callbacks on Wasm")
)]
mod panel;
#[cfg_attr(
    not(target_arch = "wasm32"),
    allow(dead_code, reason = "Called by the VIBE callbacks on Wasm")
)]
mod scope;

#[cfg(all(target_arch = "wasm32", not(test)))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}
