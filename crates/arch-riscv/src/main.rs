//! Ponto de entrada do kernel (`_start`) para RISC-V.
//! Compila para `riscv32imac-unknown-none-elf`; o boot real em QEMU/ESP32-C6
//! depende do linker script `memory.x` e de uma toolchain de riscv32, que não
//! estão disponíveis nesta sessão — validação aqui é `cargo check`.

#![no_std]
#![no_main]

/// `panic_handler` de host: o binário `arch-riscv` é riscv32-only; no host
/// o crate não é linkado nem executado, apenas checado. Um handler stub evita
/// o erro `#[panic_handler] function required` do `cargo check` no host.
#[cfg(not(target_arch = "riscv32"))]
#[panic_handler]
fn panic_host(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

#[cfg(target_arch = "riscv32")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv32")]
use arch_riscv::RiscvArch;
#[cfg(target_arch = "riscv32")]
use kernel::arch::Arch as _;
#[cfg(target_arch = "riscv32")]
use kernel::Region;
#[cfg(target_arch = "riscv32")]
use servers_hal_peripherals::hal_peripherals_entry;
#[cfg(target_arch = "riscv32")]
use servers_lvgl_server::lvgl_server_entry;
#[cfg(target_arch = "riscv32")]
use servers_vfs_server::vfs_server_entry;

// Símbolos exportados pelo linker script `memory.x` (endereços, não conteúdo).
#[cfg(target_arch = "riscv32")]
extern "C" {
    static _kernel_stack_top: usize;
    static _sikernel_data: u8;
    static _skernel_data: u8;
    static _ekernel_data: u8;
    static _skernel_bss: u8;
    static _ekernel_bss: u8;
    static _suser_stacks: u8;
    static _euser_stacks: u8;
    static _suser_bss: u8;
    static _euser_bss: u8;
}

/// Executa em M-mode fora da janela de usuário: a PMP nega acesso de U-mode a `.kernel.text`.
/// `link_section` mantém o handler separado do código de tarefas (`.user.text`).
#[cfg(target_arch = "riscv32")]
#[link_section = ".kernel.text.panic"]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {
        unsafe {
            core::arch::asm!("wfi");
        }
    }
}

// _start é escrito inteiramente em assembly para evitar o prólogo do compilador
// antes de inicializar sp e gp (item 6).
#[cfg(target_arch = "riscv32")]
global_asm!(
    ".option push",
    ".option norelax",
    ".section .init, \"ax\"",
    ".globl _start",
    "_start:",
    "la gp, __global_pointer$",
    "la sp, {0}",
    "call rust_main",
    ".option pop",
    sym _kernel_stack_top,
);

#[cfg(target_arch = "riscv32")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    // Copia .data da Flash para a RAM e zera .bss (símbolos de memory.x).
    // Sem isso, TASKS e outros estáticos nascem com lixo do BSS (UB).
    // No QEMU virt, _sikernel_data == _skernel_data (tudo em RAM), então pula a cópia.
    unsafe {
        let src = core::ptr::addr_of!(_sikernel_data) as *const u8;
        let dst = core::ptr::addr_of!(_skernel_data) as *mut u8;
        let count = core::ptr::addr_of!(_ekernel_data) as usize
            - core::ptr::addr_of!(_skernel_data) as usize;
        if src != dst {
            core::ptr::copy_nonoverlapping(src, dst, count);
        }
        let bss = core::ptr::addr_of!(_skernel_bss) as *mut u8;
        let bss_count =
            core::ptr::addr_of!(_ekernel_bss) as usize - core::ptr::addr_of!(_skernel_bss) as usize;
        core::ptr::write_bytes(bss, 0, bss_count);

        // Zera as pilhas de usuário (.user.stacks) para não nascerem com lixo.
        let stacks = core::ptr::addr_of!(_suser_stacks) as *mut u8;
        let stacks_count = core::ptr::addr_of!(_euser_stacks) as usize
            - core::ptr::addr_of!(_suser_stacks) as usize;
        core::ptr::write_bytes(stacks, 0, stacks_count);

        // Zera .user.bss (framebuffer, FILES, etc.) para não nascer com lixo.
        let ubss = core::ptr::addr_of!(_suser_bss) as *mut u8;
        let ubss_count =
            core::ptr::addr_of!(_euser_bss) as usize - core::ptr::addr_of!(_suser_bss) as usize;
        core::ptr::write_bytes(ubss, 0, ubss_count);
    }

    RiscvArch::init();
    print_banner(); // diagnóstico: banner em M-mode (funciona mesmo se U-mode falhar)

    // Cria a tarefa init e inicia o escalonador (item 5).
    // NÃO definir current_pid antes do primeiro context_switch: o trap_handler
    // trata o primeiro switch naturalmente (current_pid = 0 → save_* são no-ops).
    let init_entry: usize = init_task as *const () as usize;
    let init_pid = match kernel::add_task(1, 0, init_entry) {
        Ok(pid) => pid,
        Err(_) => loop {
            core::hint::spin_loop();
        },
    };
    // Concede à init a janela MMIO da UART NS16550 (QEMU virt) para uart_putc.
    // Sem isso, o primeiro store em 0x1000_0000 gera store access fault e mata a init.
    // SAFETY: região fixa da UART; remover quando o hal assumir a UART (Etapa C).
    unsafe {
        kernel::set_mmio(
            init_pid,
            Region {
                base: 0x1000_0000,
                top: 0x1000_1000, // janela de 4 KiB (grain PMP); UART NS16550 usa só 8 B
                r: true,
                w: true,
                x: false,
            },
        );
    }
    let idle_pid = kernel::add_task(0, 0, idle_task as *const () as usize).expect("idle");
    unsafe { kernel::set_idle(idle_pid) };
    if let Ok(lvgl_pid) = kernel::add_task(1, 0, lvgl_server_entry as *const () as usize) {
        // FRAMEBUFFER é só do lvgl-server: a região PMP 2 dele passa a ser
        // apenas a subseção .user.bss.lvgl (não mais o bss inteiro).
        unsafe { kernel::set_bss(lvgl_pid, Region { base: kernel::user_bss_lvgl_start(), top: kernel::user_bss_lvgl_end(), r: true, w: true, x: false }) };
    }
    if let Ok(vfs_pid) = kernel::add_task(1, 0, vfs_server_entry as *const () as usize) {
        unsafe { kernel::set_bss(vfs_pid, Region { base: kernel::user_bss_vfs_start(), top: kernel::user_bss_vfs_end(), r: true, w: true, x: false }) };
    }
    let _hal_pid = kernel::add_task(1, 0, hal_peripherals_entry as *const () as usize);

    // Arma o timer. MPIE será setado no trap_handler antes de cada mret.
    RiscvArch::set_timer(kernel::TICK_MS);
    // Habilita MTIE + MPIE antes do primeiro mret para que o timer dispare
    // e a preempção funcione mesmo sem nenhuma Spawn syscall.
    RiscvArch::enable_interrupts();

    // Inicia a primeira tarefa via context_switch (dispara ecall → trap_handler).
    let dummy_sp: usize = 0;
    unsafe {
        RiscvArch::context_switch(
            &dummy_sp as *const usize as *mut usize,
            0, // task_sp removido: o contexto real vive em FRAMES[slot].regs[30]; o arg é ignorado pela impl
        );
    }

    loop {
        RiscvArch::idle();
    }
}

/// Tarefa init: loop simples (substituída pelo shell ou por app real depois).
/// Tarefa init: imprime banner e contador via UART para verificar preempção.
/// Linkado na seção .user.text (acesso de U-mode permitido via PMP).
#[cfg(target_arch = "riscv32")]
#[link_section = ".user.text"]
fn init_task() -> ! {
    print_banner();
    let mut counter: usize = 0;
    loop {
        // Escreve o contador decimal seguido de newline via UART.
        let mut digits = [0u8; 16];
        let mut n = counter;
        let mut len = 0;
        if n == 0 {
            digits[len] = b'0';
            len += 1;
        } else {
            while n > 0 {
                digits[len] = b'0' + (n % 10) as u8;
                n /= 10;
                len += 1;
            }
        }
        for i in (0..len).rev() {
            uart_putc(digits[i]);
        }
        uart_putc(b'\n');
        counter = counter.wrapping_add(1);
        // Pequeno atraso para não saturar o UART e deixar o timer preemptar.
        for _ in 0..50_000 {
            core::hint::spin_loop();
        }
    }
}

/// Tarefa idle: prioridade mínima, dorme em wfi até o timer despertar uma tarefa bloqueada.
/// Linkado na seção .user.text (acesso de U-mode permitido via PMP).
#[cfg(target_arch = "riscv32")]
#[link_section = ".user.text"]
fn idle_task() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(target_arch = "riscv32")]
#[link_section = ".user.text"]
fn uart_putc(byte: u8) {
    // NS16550 no QEMU virt: endereço 0x1000_0000.
    // THR (offset 0) e LSR (offset 5); bit 5 do LSR = THRE (fila de transmissão vazia).
    const UART: usize = 0x1000_0000;
    const THR: usize = 0;
    const LSR: usize = 5;
    const LSR_THRE: u8 = 1 << 5;
    unsafe {
        // Aguarda THR vazio antes de escrever.
        loop {
            let lsr = core::ptr::read_volatile((UART + LSR) as *const u8);
            if lsr & LSR_THRE != 0 {
                break;
            }
        }
        core::ptr::write_volatile((UART + THR) as *mut u8, byte);
    }
}

#[cfg(target_arch = "riscv32")]
#[link_section = ".user.text"]
fn print_banner() {
    #[link_section = ".user.rodata"]
    static BANNER: [u8; 58] = *b"rust-microkernel-os: fase 6 (PMP + U-mode isolado) pronto\n";
    for &b in BANNER.iter() {
        uart_putc(b);
    }
}
