//! hal-peripherals — servidor de periféricos em espaço de usuário.
//!
//! Expõe UART, GPIO, SPI e I2C por mensagens IPC. O acesso real a MMIO
//! depende de PMP (ainda em stub em `arch-riscv`) e de hardware físico;
//! nesta compilação as operações de hardware são stubs.

#![no_std]

use syscall_abi::{IpcMessage, KernelError, KernelResult};

/// Operação de periférico transportada no payload de uma `IpcMessage`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeriphOp {
    UartWrite = 1,
    UartRead  = 2,
    GpioWrite = 3,
    GpioRead  = 4,
    SpiXfer   = 5,
    I2cXfer   = 6,
}

/// Resultado de uma operação de periférico.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeriphResult {
    Ok      = 0,
    NotReady = 1, // hardware/PMP não disponível ainda
    Denied   = 2, // sem permissão PMP para o endereço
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
/// Em produção valida permissões PMP e acessa MMIO; aqui retorna NotReady.
pub fn handle_ipc(_msg: &IpcMessage) -> KernelResult<IpcMessage> {
    Err(KernelError::NotReady) // sem hardware / sem PMP ainda
}

/// Escreve um byte no UART (stub: nenhum UART físico nesta compilação).
pub fn uart_write_byte(_byte: u8) -> KernelResult<()> {
    Err(KernelError::NotReady) // shortcut: ligar ao UART real quando houver placa/QEMU
}

/// Escreve uma string no UART (stub).
pub fn uart_write_str(_s: &str) -> KernelResult<()> {
    Err(KernelError::NotReady) // shortcut: idem uart_write_byte
}
