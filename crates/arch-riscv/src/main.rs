//! Ponto de entrada do kernel (`_start`) para RISC-V.
//! Compila para `riscv32imac-unknown-none-elf`; o boot real em QEMU/ESP32-C6
//! depende do linker script `memory.x` e de uma toolchain de riscv32, que não
//! estão disponíveis nesta sessão — validação aqui é `cargo check`.

#![no_std]
#![no_main]

use core::arch::global_asm;

use arch_riscv::RiscvArch;
use kernel::arch::Arch as _;

// Símbolos exportados pelo linker script `memory.x` (endereços, não conteúdo).
extern "C" {
    static _kernel_stack_top: usize;
    static _sikernel_data: u8;
    static _skernel_data: u8;
    static _ekernel_data: u8;
    static _skernel_bss: u8;
    static _ekernel_bss: u8;
}

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {
        unsafe { core::arch::asm!("wfi"); }
    }
}

// _start é escrito inteiramente em assembly para evitar o prólogo do compilador
// antes de inicializar sp e gp (item 6).
global_asm!(
    ".option push",
    ".option norelax",
    ".globl _start",
    "_start:",
    "la gp, __global_pointer$",
    "la sp, {0}",
    "call rust_main",
    ".option pop",
    sym _kernel_stack_top,
);

#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    // Copia .data da Flash para a RAM e zera .bss (símbolos de memory.x).
    // Sem isso, TASKS e outros estáticos nascem com lixo do BSS (UB).
    unsafe {
        let src = core::ptr::addr_of!(_sikernel_data) as *const u8;
        let dst = core::ptr::addr_of!(_skernel_data) as *mut u8;
        let count = core::ptr::addr_of!(_ekernel_data) as usize
            - core::ptr::addr_of!(_skernel_data) as usize;
        core::ptr::copy_nonoverlapping(src, dst, count);
        let bss = core::ptr::addr_of!(_skernel_bss) as *mut u8;
        let bss_count = core::ptr::addr_of!(_ekernel_bss) as usize
            - core::ptr::addr_of!(_skernel_bss) as usize;
        core::ptr::write_bytes(bss, 0, bss_count);
    }

    RiscvArch::init();

    // Cria a tarefa init e inicia o escalonador (item 5).
    // NÃO definir current_pid antes do primeiro context_switch: o trap_handler
    // trata o primeiro switch naturalmente (current_pid = 0 → save_* são no-ops).
    let init_entry: usize = init_task as *const () as usize;
    let init_pid = match kernel::add_task(0, 0, init_entry) {
        Ok(pid) => pid,
        Err(_) => loop {
            core::hint::spin_loop();
        },
    };

    // Arma o timer. MPIE será setado no trap_handler antes de cada mret.
    RiscvArch::set_timer(kernel::TICK_MS);

    // Inicia a primeira tarefa via context_switch (dispara ecall → trap_handler).
    let dummy_sp: usize = 0;
    unsafe {
        RiscvArch::context_switch(
            &dummy_sp as *const usize as *mut usize,
            kernel::task_sp(init_pid),
        );
    }

    loop {
        RiscvArch::idle();
    }
}

/// Tarefa init: loop simples (substituída pelo shell ou por app real depois).
fn init_task() -> ! {
    loop {
        unsafe { core::arch::asm!("wfi"); }
    }
}

fn uart_putc(_byte: u8) {
    /* stub: escreve no UART do alvo quando houver hardware. */
}

fn print_banner() {
    let banner = b"rust-microkernel-os: fase 1 (trait Arch + syscall-abi) pronto\n";
    for &b in banner {
        uart_putc(b);
    }
}
