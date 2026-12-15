#![no_std]

// AVISO: STUB NAO IMPLEMENTADO. context_switch retorna normalmente,
// o que viola o contrato da trait Arch ("nunca retorna").
// Nao linkar esta crate em nenhum firmware.

use kernel::arch::Arch;
use kernel::Region;

/// Placeholder da Fase N (conforme PROMPT_MICROKERNEL_RUST_LVGL.md).
/// Esta crate será preenchida quando a respectiva fase for implementada.
pub struct ArmArch;

impl Arch for ArmArch {
    fn init() {}
    unsafe fn context_switch(_current_sp: *mut usize, _next_sp: usize) {}
    fn set_timer(_ticks: u64) {}
    fn enable_interrupts() {}
    fn configure_pmp() {}
    fn apply_regions(_regions: &[Region; 4]) {}
    unsafe fn enter_user_mode(_entry: usize, _sp: usize) {}
    fn idle() {}
}
