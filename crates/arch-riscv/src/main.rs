//! Ponto de entrada do kernel (`_start`) para RISC-V.
//! Compila para `riscv32imac-unknown-none-elf`; o boot real em QEMU/ESP32-C6
//! depende do linker script `memory.x` e de uma toolchain de riscv32, que não
//! estão disponíveis nesta sessão — validação aqui é `cargo check`.

#![no_std]
#![no_main]

use arch_riscv::RiscvArch;
use kernel::arch::Arch as _;

// Símbolo exportado pelo linker script `memory.x`: topo da pilha do kernel.
extern "C" {
    static _kernel_stack_top: usize;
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
        core::arch::asm!("la sp, {0}", sym _kernel_stack_top);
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
