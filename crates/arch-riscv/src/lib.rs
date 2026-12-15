//! arch-riscv — implementação da trait `Arch` para RISC-V (ESP32-C3/C6 / QEMU virt).
//!
//! Este arquivo é um esqueleto da Fase 1: compila para `riscv32imac-unknown-none-elf`
//! mas o comportamento real em hardware (PMP, timer CLINT, User Mode) ainda depende
//! do alvo concreto e não é verificável sem QEMU/placa.

#![no_std]

#[cfg(target_arch = "riscv32")]
use core::arch::{asm, global_asm};

#[cfg(target_arch = "riscv32")]
use kernel::arch::Arch;
use kernel::Region;
#[cfg(target_arch = "riscv32")]
use syscall_abi::Syscall;

// Monta o vetor de trap em trap.S. Sem isso `trap_entry` fica indefinido e o
// link do binário falha (o `cargo check` não linka e não detecta).
#[cfg(target_arch = "riscv32")]
global_asm!(include_str!("trap.S"));

pub struct RiscvArch;

#[cfg(target_arch = "riscv32")]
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
    /// Início do código de tarefas (seção .user.text), alinhado a 4K.
    static _suser_text: u8;
    static _euser_text: u8;
    /// Fim da RAM do kernel, definido pelo linker script.
    static _kernel_ram_end: u8;
}

/// Timer já habilitado (set depois da primeira tarefa).
#[cfg(target_arch = "riscv32")]
static mut TIMER_ENABLED: bool = false;
#[cfg(target_arch = "riscv32")]
static mut DIAG_COUNT: usize = 0;
#[cfg(target_arch = "riscv32")]
const DIAG_MAX: usize = 32;

/// Handler de trap chamado por `trap.S`.
/// Recebe mcause, mepc, ponteiro do trap frame e os argumentos de syscall salvos.
/// Retorna o endereço do frame na pilha do kernel a ser restaurado pelo `trap.S`.
#[cfg(target_arch = "riscv32")]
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
            // Só MTIP (code 7) é timer; outras interrupções não avançam o tick.
            if cause == 7 {
                kernel::save_current_mepc(_mepc);
                kernel::tick();
                // Rearme o timer para o próximo tick.
                RiscvArch::set_timer(kernel::TICK_MS);
            }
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
                // Armar ANTES de ligar: o inverso deixava MTIP pendente com MIE=1
                // dentro do handler (risco de trap aninhado na pilha errada).
                RiscvArch::set_timer(kernel::TICK_MS);
                RiscvArch::enable_interrupts();
            }
            // SAFETY: tf_sp aponta para o frame de 31 registradores salvo por
            // trap.S; o slot a0 está no deslocamento 8*4 do frame. Escreve o
            // retorno da syscall para ser restaurado por LOAD_GPREGS ao usuário.
            core::ptr::write_unaligned((tf_sp as *mut usize).add(8), ret);
        } else {
            // Lê mstatus/mpp uma única vez (fora do bloco de diag para poder
            // usar mpp na decisão abaixo).
            let mstatus_val: usize;
            core::arch::asm!("csrr {0}, mstatus", out(reg) mstatus_val);
            let mpp = (mstatus_val >> 11) & 3;

            if DIAG_COUNT >= DIAG_MAX {
                dbg_putc(b'X');
                dbg_putc(b'\n');
            } else {
                DIAG_COUNT += 1;
                let inside = core::ptr::addr_of!(_suser_text) as usize <= _mepc
                    && _mepc < core::ptr::addr_of!(_euser_text) as usize;
                dbg_putc(b'F');
                dbg_hex(mcause);
                dbg_putc(b' ');
                dbg_hex(_mepc);
                dbg_putc(b' ');
                dbg_putc(if inside { b'I' } else { b'O' });
                // RISC-V mstatus.MPP: U=00, S=01, M=11. O trap grava o modo
                // de origem; uma falha de U-mode tem MPP=0 (não 1).
                dbg_putc(if mpp == 0 { b'U' } else { b'M' });
                dbg_putc(b'\n');
            }

            // Fault em M-mode = bug do kernel: matar a tarefa atual culparia
            // código de usuário inocente. Parar com diagnóstico ('P') em vez
            // de loopar faults ou seguir com estado corrompido.
            if mpp == 3 {
                dbg_putc(b'P');
                dbg_putc(b'\n');
                loop {
                    unsafe { core::arch::asm!("wfi"); }
                }
            }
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
        // Configura PMP para as regiões da próxima tarefa antes do mret (A2).
        RiscvArch::apply_regions(&kernel::task_regions(next_pid));
        kernel::set_next_mepc(kernel::task_mepc(next_pid));
        // mscratch = topo da pilha do kernel para que a próxima entrada de trap
        // (`csrrw sp, mscratch, sp` em trap.S) rode sempre na pilha dedicada do kernel.
        // trap.S restaura sp = sp do usuário da próxima tarefa (slot 30 do frame)
        // sem tocar em nenhum GPR restaurado, então não corrompe `t0` (bug P0).
        core::arch::asm!("csrw mscratch, {0}",
            in(reg) core::ptr::addr_of!(_kernel_stack_top) as usize);

        // Retorna o endereço do frame na pilha do kernel; o trap.S restaura
        // os registradores de lá e faz mret para a próxima tarefa.
        tf_sp
    }
}

/// Diagnóstico: byte direto na UART do QEMU (M-mode; PMP não afeta).
#[cfg(target_arch = "riscv32")]
fn dbg_putc(b: u8) {
    unsafe {
        // Poll com limite: nunca congela dentro do trap.
        for _ in 0..2000 {
            if core::ptr::read_volatile(0x1000_0005 as *const u8) & 0x20 != 0 {
                core::ptr::write_volatile(0x1000_0000 as *mut u8, b);
                return;
            }
        }
    }
}

#[cfg(target_arch = "riscv32")]
fn dbg_hex(v: usize) {
    for i in (0..8).rev() {
        let d = ((v >> (i * 4)) & 0xF) as u8;
        dbg_putc(if d < 10 { b'0' + d } else { b'a' + d - 10 });
    }
}

#[cfg(target_arch = "riscv32")]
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
    /// `ticks` está em ms; o mtime do QEMU virt roda a 10 MHz (MTIME_HZ).
    fn set_timer(ticks: u64) {
        // CLINT (QEMU virt): base 0x0200_0000.
        // mtime em 0x0200_BFF8, mtimecmp hart 0 em 0x0200_4000.
        const MTIME_LO: usize = 0x0200_BFF8;
        const MTIME_HI: usize = 0x0200_BFFC;
        const MTIMECMP_LO: usize = 0x0200_4000;
        const MTIMECMP_HI: usize = 0x0200_4004;
        // Frequência do mtime (QEMU virt CLINT roda a 10 MHz).
        const MTIME_HZ: u64 = 10_000_000;
        unsafe {
            // Leitura consistente de 64 bits do mtime em RV32: padrão hi/lo/hi
            // com retry. Evita ler um valor inconsistente se o timer avançar
            // entre as leituras de lo e hi.
            let mut mtime_hi = core::ptr::read_volatile(MTIME_HI as *const u32) as u64;
            let mut mtime_lo = core::ptr::read_volatile(MTIME_LO as *const u32) as u64;
            loop {
                let hi_again = core::ptr::read_volatile(MTIME_HI as *const u32) as u64;
                if hi_again == mtime_hi {
                    break;
                }
                mtime_hi = hi_again;
                mtime_lo = core::ptr::read_volatile(MTIME_LO as *const u32) as u64;
            }
            let mtime = (mtime_hi << 32) | mtime_lo;
            let ticks_cycles = ticks * MTIME_HZ / 1000;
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
            // pmpaddr1: [0x1000_0000, 0x1000_1000) TOR RW (janela UART 4 KiB, grain PMP)
            // pmpaddr2: OFF
            // pmpaddr3: [_suser_start, _kernel_ram_end) TOR RWX (janela de usuário)
            core::arch::asm!("csrw pmpaddr0, {0}", in(reg) 0x1000_0000usize >> 2);
            core::arch::asm!("csrw pmpaddr1, {0}", in(reg) 0x1000_1000usize >> 2);
            core::arch::asm!("csrw pmpaddr2, {0}", in(reg) us >> 2);
            core::arch::asm!("csrw pmpaddr3, {0}", in(reg) ue >> 2);
            // e0 OFF | e1 TOR RW (UART) | e2 OFF | e3 TOR RWX (janela de usuário)
            core::arch::asm!("csrw pmpcfg0, {0}", in(reg) 0x0F00_0B00usize);
        }
    }

    /// Configura PMP para as 4 regiões de uma tarefa (8 entradas PMP:
    /// 4 pares base-OFF + TOR). Cada região `i` usa pmpaddr[2i] = base OFF e
    /// pmpaddr[2i+1] = top TOR com permissões R/W/X. Chamado na troca de contexto (A2).
    /// SAFETY: Programa registradores CSR de PMP (pmpaddr0..7, pmpcfg0, pmpcfg1).
    /// Chamado apenas em M-mode durante trap_handler, antes do mret para a tarefa.
    fn apply_regions(regions: &[Region; 4]) {
        let (addrs, cfg0, cfg1) = encode_pmp(regions);
        unsafe {
            // Escreve todos os pmpaddr antes dos pmpcfg para não deixar uma
            // configuração inconsistente (addr novo com cfg antigo) mesmo que por um instante.
            core::arch::asm!("csrw pmpaddr0, {0}", in(reg) addrs[0]);
            core::arch::asm!("csrw pmpaddr1, {0}", in(reg) addrs[1]);
            core::arch::asm!("csrw pmpaddr2, {0}", in(reg) addrs[2]);
            core::arch::asm!("csrw pmpaddr3, {0}", in(reg) addrs[3]);
            core::arch::asm!("csrw pmpcfg0, {0}", in(reg) cfg0);
            core::arch::asm!("csrw pmpaddr4, {0}", in(reg) addrs[4]);
            core::arch::asm!("csrw pmpaddr5, {0}", in(reg) addrs[5]);
            core::arch::asm!("csrw pmpaddr6, {0}", in(reg) addrs[6]);
            core::arch::asm!("csrw pmpaddr7, {0}", in(reg) addrs[7]);
            core::arch::asm!("csrw pmpcfg1, {0}", in(reg) cfg1);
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

/// Codifica 4 regiões em 8 endereços PMP e 2 palavras de configuração.
/// Puro: sem acesso a CSR, testável no host.
/// Retorna (pmpaddr0..7, pmpcfg0, pmpcfg1).
/// Codificação RISC-V pmpcfg byte: R=bit0, W=bit1, X=bit2, A=bits3-4 (TOR = 1<<3).
/// Cada região `i` ocupa a entrada par (OFF, base) e ímpar (TOR, top+perms).
fn encode_pmp(regions: &[Region; 4]) -> ([usize; 8], usize, usize) {
    let mut addrs: [usize; 8] = [0; 8];
    let mut cfg0: usize = 0;
    let mut cfg1: usize = 0;

    for (i, region) in regions.iter().enumerate() {
        // Grain PMP = 4 KiB (QEMU virt e ESP32-C3/C6): o hardware zera os bits
        // baixos de pmpaddr. Base p/ baixo e topo p/ CIMA, senão a cauda da
        // última página é negada (uma janela MMIO de 256 B virava região vazia).
        let base = region.base & !0xFFF;
        let top = region.top.saturating_add(0xFFF) & !0xFFF;
        addrs[2 * i] = base >> 2;
        addrs[2 * i + 1] = top >> 2;
        if top > base {
            let p: usize = (region.r as usize)
                | (region.w as usize) << 1
                | (region.x as usize) << 2
                | (1 << 3); // TOR
            let byte = 2 * i + 1; // entrada TOR da região i
            if byte < 4 {
                cfg0 |= p << (8 * byte);
            } else {
                cfg1 |= p << (8 * (byte - 4));
            }
        }
        // Entradas pares (OFF) ficam com cfg = 0x00; não protegem nada sozinhas,
        // apenas servem de base (lower bound) para a entrada TOR ímpar vizinha.
    }

    (addrs, cfg0, cfg1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_rw_regiao_1_cfg0_byte3() {
        let mut regions = [Region { base: 0, top: 0, r: false, w: false, x: false }; 4];
        regions[1] = Region {
            base: 0x1000,
            top: 0x2000,
            r: true,
            w: true,
            x: false,
        };
        let (_addrs, cfg0, _cfg1) = encode_pmp(&regions);
        // Região 1 → entrada TOR 3 → cfg0 byte 3 (bits 24-31)
        // RW = R(1) | W(2) | X(0) | TOR(8) = 0x0B
        assert_eq!((cfg0 >> 24) & 0xFF, 0x0B);
    }

    #[test]
    fn encode_rx_regiao_2_cfg1_byte1() {
        let mut regions = [Region { base: 0, top: 0, r: false, w: false, x: false }; 4];
        regions[2] = Region {
            base: 0x1000,
            top: 0x2000,
            r: true,
            w: false,
            x: true,
        };
        let (_addrs, _cfg0, cfg1) = encode_pmp(&regions);
        // Região 2 → entrada TOR 5 → cfg1 byte 1 (bits 8-15)
        // RX = R(1) | W(0) | X(4) | TOR(8) = 0x0D
        assert_eq!((cfg1 >> 8) & 0xFF, 0x0D);
    }

    #[test]
    fn encode_vazia_nao_gera_permissao() {
        let regions = [Region { base: 0, top: 0, r: false, w: false, x: false }; 4];
        let (_addrs, cfg0, cfg1) = encode_pmp(&regions);
        assert_eq!(cfg0, 0);
        assert_eq!(cfg1, 0);
    }

    #[test]
    fn encode_enderecos_deslocados_por_2() {
        let regions = [Region {
            base: 0x1000,
            top: 0x2000,
            r: true,
            w: true,
            x: true,
        }; 4];
        let (addrs, _, _) = encode_pmp(&regions);
        // base >> 2 = 0x400, top >> 2 = 0x800
        assert_eq!(addrs[0], 0x1000 >> 2);
        assert_eq!(addrs[1], 0x2000 >> 2);
    }

    #[test]
    fn encode_alinha_grain_4k() {
        // Grain PMP = 4 KiB: base desce para baixo, topo sobe para cima.
        let mut regions = [Region { base: 0, top: 0, r: false, w: false, x: false }; 4];
        regions[0] = Region {
            base: 0x1500, // nao alinhado: deve descer para 0x1000
            top: 0x2A00,  // nao alinhado: deve subir para 0x3000
            r: true,
            w: true,
            x: false,
        };
        let (addrs, _, _) = encode_pmp(&regions);
        // pmpaddr = endereco_alinhado >> 2
        assert_eq!(addrs[0], 0x1000 >> 2);
        assert_eq!(addrs[1], 0x3000 >> 2);
    }
}
