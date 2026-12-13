//! Ponto de entrada do kernel (`_start`) para RISC-V.
//! Compila para `riscv32imac-unknown-none-elf`; o boot real em QEMU/ESP32-C6
//! depende do linker script `memory.x` e de uma toolchain de riscv32, que não
//! estão disponíveis nesta sessão — validação aqui é `cargo check`.

#![no_std]
#![no_main]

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

#[no_mangle]
pub extern "C" fn _start() -> ! {
    // Ponteiro de pilha no topo de RAM_KERNEL (símbolo exportado por memory.x).
    unsafe {
        core::arch::asm!(
            ".option push",
            ".option norelax",
            "la gp, __global_pointer$",
            ".option pop",
        );
        core::arch::asm!("la sp, {0}", sym _kernel_stack_top);
    }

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

    // Banner de boot via UART (stub: sem hardware UART nesta compilação).
    print_banner();

    loop {
        RiscvArch::idle();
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
