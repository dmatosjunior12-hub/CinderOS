//! hal-peripherals — servidor de periféricos em espaço de usuário.
//!
//! Expõe UART, GPIO, SPI e I2C por mensagens IPC. O acesso real a MMIO
//! depende de PMP (ainda em stub em `arch-riscv`) e de hardware físico;
//! nesta compilação as operações de hardware são stubs.

#![no_std]

use syscall_abi::{IpcMessage, KernelError, KernelResult, Syscall};

/// Operação de periférico transportada no payload de uma `IpcMessage`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeriphOp {
    UartWrite = 1,
    UartRead = 2,
    GpioWrite = 3,
    GpioRead = 4,
    SpiXfer = 5,
    I2cXfer = 6,
}

/// Resultado de uma operação de periférico.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeriphResult {
    Ok = 0,
    NotReady = 1, // hardware/PMP não disponível ainda
    Denied = 2,   // sem permissão PMP para o endereço
}

/// Requisição de periférico (cabeca do payload da IpcMessage).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PeriphReq {
    pub op: PeriphOp,
    pub arg0: usize, // pino / endereço / fd
    pub arg1: usize, // valor / comprimento
    pub arg2: usize, // flags / tempo de espera
}

/// Handler de uma mensagem IPC destinada ao servidor de periféricos.
/// Em produção valida permissões PMP e acessa MMIO; aqui responde NotReady.
///
/// Nao retorna Err(NotReady): isso faria hal_peripherals_entry descartar a
/// resposta (o `if let Ok` no entry point nao casa). Em vez disso, envia Ok
/// com PeriphResult::NotReady no payload para o cliente receber resposta.
pub fn handle_ipc(_msg: &IpcMessage) -> KernelResult<IpcMessage> {
    let mut resp_msg = IpcMessage {
        src: _msg.dst,
        dst: _msg.src,
        payload: [0; 64],
        flags: 0,
    };
    unsafe {
        core::ptr::write_unaligned(
            resp_msg.payload.as_mut_ptr() as *mut PeriphResult,
            PeriphResult::NotReady,
        );
    }
    Ok(resp_msg)
}

/// Escreve um byte no UART (stub: nenhum UART físico nesta compilação).
pub fn uart_write_byte(_byte: u8) -> KernelResult<()> {
    Err(KernelError::NotReady) // shortcut: ligar ao UART real quando houver placa/QEMU
}

/// Escreve uma string no UART (stub).
pub fn uart_write_str(_s: &str) -> KernelResult<()> {
    Err(KernelError::NotReady) // shortcut: idem uart_write_byte
}

/// Faixa de syscall para o kernel (roda em .user.text, acesso de U-mode permitido via PMP).
#[link_section = ".user.text"]
fn syscall(n: Syscall, a0: usize, a1: usize, a2: usize) -> usize {
    #[cfg(target_arch = "riscv32")]
    {
        let ret: usize;
        unsafe {
            core::arch::asm!(
                "ecall",
                in("a7") n as usize,
                in("a0") a0,
                in("a1") a1,
                in("a2") a2,
                lateout("a0") ret,
                options(nostack),
            );
        }
        ret
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        // Em host, ecall nao existe; retorna 0 (NotReady) para nao travar testes.
        let _ = (n, a0, a1, a2);
        0
    }
}

/// Entry point da tarefa servidor de periféricos.
/// Loop: recebe IPC, processa via `handle_ipc`, responde, faz Yield.
#[link_section = ".user.text"]
#[no_mangle]
pub extern "C" fn hal_peripherals_entry() -> ! {
    loop {
        let mut msg = IpcMessage {
            src: 0,
            dst: 0,
            payload: [0; 64],
            flags: 0,
        };
        let ret = syscall(Syscall::IpcRecv, 0, &mut msg as *mut IpcMessage as usize, 0);
        if ret == 0 {
            if let Ok(resp) = handle_ipc(&msg) {
                syscall(
                    Syscall::IpcSend,
                    msg.src,
                    &resp as *const IpcMessage as usize,
                    0,
                );
            }
        }
        syscall(Syscall::Yield, 0, 0, 0);
    }
}
