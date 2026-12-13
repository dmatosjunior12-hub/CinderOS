//! ABI compartilhada entre kernel e espaço de usuário.
//! Números de syscall, códigos de erro e structs de IPC usados via `ecall`/`svc`.

#![no_std]

use core::fmt;

/// Números de syscall transmitidos ao kernel via `ecall` (RISC-V) / `svc` (ARM).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syscall {
    Yield = 0,
    Sleep = 1,
    Spawn = 2,
    IpcSend = 3,
    IpcRecv = 4,
    IpcCall = 5,
    IrqBind = 6,
    Invalid = 7,
    GetTickCount = 8,
    Delete = 9,
}

/// Mensagem IPC: até 64 bytes, cabe nos registradores sem alocação dinâmica.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct IpcMessage {
    pub src: usize,
    pub dst: usize,
    pub payload: [u8; 64],
    pub flags: usize,
}

/// Códigos de erro do kernel.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelError {
    None = 0,
    NoMem = 1,
    InvalidTask = 2,
    NotReady = 3,
    Denied = 4,
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KernelError::None => write!(f, "none"),
            KernelError::NoMem => write!(f, "out of memory"),
            KernelError::InvalidTask => write!(f, "invalid task"),
            KernelError::NotReady => write!(f, "not ready"),
            KernelError::Denied => write!(f, "denied"),
        }
    }
}

/// Tipo de resultado do kernel.
pub type KernelResult<T> = Result<T, KernelError>;
