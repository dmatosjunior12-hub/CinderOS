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
}

/// Handler de trap chamado por `trap.S`.
/// Recebe mcause, mepc, ponteiro do trap frame e os argumentos de syscall salvos.
/// Retorna o novo stack pointer a ser restaurado pelo `trap.S`.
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
        let _pid = kernel::current_pid();
        kernel::save_current_sp(tf_sp);
        kernel::save_current_mepc(_mepc);

        let cause = mcause & 0xFFF;
        let is_interrupt = mcause & (1 << (usize::BITS - 1)) != 0;

        if is_interrupt {
            kernel::tick();
        } else if cause == 8 || cause == 11 {
            // ecall -> syscall (cause 8 = U-mode, 11 = M-mode; o esqueleto ainda
            // roda em M-mode, então context_switch dispara cause 11).
            let s = match syscall {
                0 => Syscall::Yield,
                1 => Syscall::Sleep,
                2 => Syscall::Spawn,
                3 => Syscall::IpcSend,
                4 => Syscall::IpcRecv,
                5 => Syscall::IpcCall,
                6 => Syscall::IrqBind,
                _ => Syscall::Yield,
            };
            let ret = kernel::syscall_handler(s, arg0, arg1, arg2);
            // SAFETY: tf_sp aponta para o frame de 32 registradores salvo por
            // trap.S; o slot a0 está no deslocamento 8*4 do frame. Escreve o
            // retorno da syscall para ser restaurado por LOAD_GPREGS ao usuário.
            core::ptr::write_unaligned((tf_sp as *mut usize).add(8), ret);
        }

        let next_pid = kernel::schedule_next();
        kernel::set_current_pid(next_pid);
        kernel::set_next_mepc(kernel::task_mepc(next_pid));
        kernel::task_sp(next_pid)
    }
}

impl Arch for RiscvArch {
    fn init() {
        Self::configure_pmp();
        let entry: usize = trap_entry as *const () as usize;
        unsafe {
            asm!("csrw mtvec, {0}", in(reg) entry);
        }
        Self::set_timer(kernel::TICK_MS);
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

    fn set_timer(_ticks: u64) {
        // stub: programar mtimecmp (CLINT/QEMU virt) pendente de alvo concreto.
    }

    fn configure_pmp() {
        // stub: configurar regiões PMP (NAPOT) pendente de alvo concreto.
    }

    unsafe fn enter_user_mode(_entry: usize, _sp: usize) {
        // stub: mstatus.MPP = U, mepc = entry, msp = sp, mret.
    }

    fn idle() {
        unsafe {
            asm!("wfi");
        }
    }

}
