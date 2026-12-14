//! arch-riscv — implementação da trait `Arch` para RISC-V (ESP32-C3/C6 / QEMU virt).
//!
//! Este arquivo é um esqueleto da Fase 1: compila para `riscv32imac-unknown-none-elf`
//! mas o comportamento real em hardware (PMP, timer CLINT, User Mode) ainda depende
//! do alvo concreto e não é verificável sem QEMU/placa.

#![no_std]

use core::arch::{asm, global_asm};

use kernel::arch::Arch;
use syscall_abi::Syscall;

// Monta o vetor de trap em trap.S. Sem isso `trap_entry` fica indefinido e o
// link do binário falha (o `cargo check` não linka e não detecta).
global_asm!(include_str!("trap.S"));

pub struct RiscvArch;

extern "C" {
    /// Ponto de entrada de trap, definido em `trap.S` (seção `.trap`).
    fn trap_entry();
    /// `mepc` da próxima tarefa, definido no kernel e escrito por
    /// `trap_handler` antes da troca de contexto.
    static mut NEXT_MEPC: usize;
    /// Fim do .bss do kernel, definido pelo linker script.
    static mut _ekernel_bss: usize;
    /// Topo da pilha dedicada do kernel (modo Machine), usado para inicializar mscratch.
    static _kernel_stack_top: usize;
    /// Início da janela de usuário (depois da pilha do kernel), alinhado a 4K.
    static _suser_start: u8;
    /// Fim da RAM do kernel, definido pelo linker script.
    static _kernel_ram_end: u8;
}

/// Timer já habilitado (set depois da primeira tarefa).
static mut TIMER_ENABLED: bool = false;

/// Handler de trap chamado por `trap.S`.
/// Recebe mcause, mepc, ponteiro do trap frame e os argumentos de syscall salvos.
/// Retorna o endereço do frame na pilha do kernel a ser restaurado pelo `trap.S`.
#[no_mangle]
pub extern "C" fn trap_handler(
    mcause: usize,
    _mepc: usize,
    tf_sp: usize,
    syscall: usize,
    arg0: usize,
    arg1: usize,
    arg2: usize,
) -> usize {
    unsafe {
        let old_pid = kernel::current_pid();

        let cause = mcause & 0xFFF;
        let is_interrupt = mcause & (1 << (usize::BITS - 1)) != 0;

        if is_interrupt {
            kernel::save_current_mepc(_mepc);
            kernel::tick();
            // Rearme o timer para o próximo tick.
            RiscvArch::set_timer(kernel::TICK_MS);
        } else if cause == 8 || cause == 11 {
            // ecall -> syscall (cause 8 = U-mode, 11 = M-mode).
            // Salva mepc + 4 para a tarefa retomar após o ecall, não nele.
            kernel::save_current_mepc(_mepc.wrapping_add(4));
            let s = match syscall {
                0 => Syscall::Yield,
                1 => Syscall::Sleep,
                2 => Syscall::Spawn,
                3 => Syscall::IpcSend,
                4 => Syscall::IpcRecv,
                5 => Syscall::IpcCall,
                6 => Syscall::IrqBind,
                8 => Syscall::GetTickCount,
                9 => Syscall::Delete,
                _ => Syscall::Invalid,
            };
            let ret = kernel::syscall_handler(s, arg0, arg1, arg2);
            // Habilita interrupções de timer após a primeira tarefa ser criada.
            if s == Syscall::Spawn && ret != 0 {
                RiscvArch::enable_interrupts();
                RiscvArch::set_timer(kernel::TICK_MS);
            }
            // SAFETY: tf_sp aponta para o frame de 31 registradores salvo por
            // trap.S; o slot a0 está no deslocamento 8*4 do frame. Escreve o
            // retorno da syscall para ser restaurado por LOAD_GPREGS ao usuário.
            core::ptr::write_unaligned((tf_sp as *mut usize).add(8), ret);
        } else {
            // Exceção não-ecall: tarefa com fault é removida, scheduler pega próxima.
            kernel::kill_current();
        }

        // SAFETY: tf_sp aponta para o frame de 31 usizes na pilha do kernel.
        // old_pid == 0 não salva nada (nenhuma tarefa em execução ainda).
        if old_pid != 0 {
            kernel::save_frame(old_pid, tf_sp);
        }

        // Restaura MPIE e ajusta MPP no mret: limpa MPP (bits 12-11) e seta
        // bit 7 (MPIE) para manter interrupções ativas na próxima tarefa.
        unsafe {
            let mut mstatus: usize;
            core::arch::asm!("csrr {0}, mstatus", out(reg) mstatus);
            core::arch::asm!(
                "csrw mstatus, {0}",
                in(reg) (mstatus & !(3 << 11)) | (1 << 7)
            );
        }

        let mut next_pid = kernel::schedule_next();
        // Carrega o frame da próxima tarefa de FRAMES para a pilha do kernel,
        // com fallback para a idle se o PID for inválido.
        if !kernel::load_frame(next_pid, tf_sp) {
            next_pid = kernel::idle_pid();
            kernel::load_frame(next_pid, tf_sp);
        }
        kernel::set_current_pid(next_pid);
        kernel::set_next_mepc(kernel::task_mepc(next_pid));
        // Retorna o endereço do frame na pilha do kernel; o trap.S restaura
        // os registradores de lá e faz mret para a próxima tarefa.
        tf_sp
    }
}

impl Arch for RiscvArch {
    fn init() {
        Self::configure_pmp();
        let entry: usize = trap_entry as *const () as usize;
        unsafe {
            asm!("csrw mtvec, {0}", in(reg) entry);
            // Inicializa mscratch com o topo da pilha do kernel: na entrada de trap,
            // `csrrw sp, mscratch, sp` troca sp do usuário com este valor, garantindo
            // que o trap sempre rode na pilha dedicada do kernel.
            asm!("csrw mscratch, {0}", in(reg) core::ptr::addr_of!(_kernel_stack_top) as usize);
        }
        // Liga MTIE (bit 7 de mie) para o timer do kernel gerar interrupções.
        // Sem isso, a init_task entra em wfi e nunca acorda.
        unsafe {
            core::arch::asm!("csrs mie, {0}", in(reg) 1 << 7);
        }
        // Captura gp/tp do contexto de boot para os frames iniciais das tarefas.
        // O kernel nunca lê registradores diretamente; esses valores vêm do arch.
        unsafe {
            let gp: usize;
            core::arch::asm!("mv {0}, gp", out(reg) gp);
            let tp: usize;
            core::arch::asm!("mv {0}, tp", out(reg) tp);
            kernel::set_task_defaults(gp, tp);
        }
    }

    unsafe fn context_switch(_current_sp: *mut usize, next_sp: usize) {
        unsafe {
            kernel::set_next_sp(next_sp);
        }
        // `ecall` dispara o trap_handler, que efetiva a troca de contexto.
        // a7 = número da syscall (0 = Yield); a0 recebe o novo sp (descartado aqui).
        unsafe {
            asm!("ecall", in("a7") 0, lateout("a0") _, options(nostack));
        }
    }

    /// Apenas reprograma mtimecmp (rearme). Não habilita MIE/MTIE.
    /// `ticks` está em ms; o mtime do QEMU virt roda a 10 MHz → 1 ms = 10_000 ciclos.
    fn set_timer(ticks: u64) {
        // CLINT (QEMU virt): base 0x0200_0000.
        // mtime em 0x0200_BFF8, mtimecmp hart 0 em 0x0200_4000.
        const MTIME_LO: usize = 0x0200_BFF8;
        const MTIME_HI: usize = 0x0200_BFFC;
        const MTIMECMP_LO: usize = 0x0200_4000;
        const MTIMECMP_HI: usize = 0x0200_4004;
        unsafe {
            let ticks_cycles = ticks * 10_000;
            let mtime_lo = core::ptr::read_volatile(MTIME_LO as *const u32);
            let mtime_hi = core::ptr::read_volatile(MTIME_HI as *const u32);
            let mtime = (mtime_hi as u64) << 32 | mtime_lo as u64;
            let target = mtime + ticks_cycles;
            // Ordem segura para escrita de 64 bits em RV32: hi = -1 primeiro
            // (desarma interrupção durante a atualização), depois lo, depois hi.
            core::ptr::write_volatile(MTIMECMP_HI as *mut u32, 0xFFFF_FFFF);
            core::ptr::write_volatile(MTIMECMP_LO as *mut u32, target as u32);
            core::ptr::write_volatile(MTIMECMP_HI as *mut u32, (target >> 32) as u32);
        }
    }

    fn configure_pmp() {
        unsafe {
            let us = core::ptr::addr_of!(_suser_start) as usize;
            let ue = core::ptr::addr_of!(_kernel_ram_end) as usize;
            // pmpaddr0: [0, 0x1000_0000) OFF (abaixo da RAM do QEMU, nega tudo lá)
            // pmpaddr1: [0x1000_0000, 0x1000_0100) TOR RW (janela UART do QEMU virt)
            // pmpaddr2: OFF
            // pmpaddr3: [_suser_start, _kernel_ram_end) TOR RWX (janela de usuário)
            core::arch::asm!("csrw pmpaddr0, {0}", in(reg) 0x1000_0000usize >> 2);
            core::arch::asm!("csrw pmpaddr1, {0}", in(reg) 0x1000_0100usize >> 2);
            core::arch::asm!("csrw pmpaddr2, {0}", in(reg) us >> 2);
            core::arch::asm!("csrw pmpaddr3, {0}", in(reg) ue >> 2);
            // e0 OFF | e1 TOR RW (UART) | e2 OFF | e3 TOR RWX (janela de usuário)
            core::arch::asm!("csrw pmpcfg0, {0}", in(reg) 0x0F00_0B00usize);
        }
    }

    unsafe fn enter_user_mode(_entry: usize, _sp: usize) {
        // stub: mstatus.MPP = U, mepc = entry, msp = sp, mret.
    }

    fn idle() {
        unsafe {
            asm!("wfi");
        }
    }

    /// Habilita MTIE (mie bit 7) e MPIE (mstatus bit 7) uma única vez.
    /// MPIE é restaurado em MIE pelo mret, então interrupções ficam ativas na tarefa.
    fn enable_interrupts() {
        unsafe {
            if TIMER_ENABLED {
                return;
            }
            let mut mie: usize;
            core::arch::asm!("csrr {0}, mie", out(reg) mie);
            core::arch::asm!("csrw mie, {0}", in(reg) mie | (1 << 7));
            let mut mstatus: usize;
            core::arch::asm!("csrr {0}, mstatus", out(reg) mstatus);
            core::arch::asm!("csrw mstatus, {0}", in(reg) mstatus | (1 << 7));
            TIMER_ENABLED = true;
        }
    }
}
