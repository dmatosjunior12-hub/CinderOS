//! vfs-server — servidor de sistema de arquivos virtual em espaço de usuário.
//!
//! Gerencia partição Flash (LittleFS) e/ou cartão SD (FAT32) expondo operações
//! `OPEN`, `READ`, `WRITE`, `STAT`, `READDIR`, `CLOSE` via IPC. O acesso real
//! ao armazenamento depende de hardware/PMP (stubs nesta compilação).

#![no_std]

use syscall_abi::{IpcMessage, KernelError, KernelResult};

/// Operação de VFS transportada no payload de uma `IpcMessage`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VfsOp {
    Open = 1,
    Read = 2,
    Write = 3,
    Stat = 4,
    Readdir = 5,
    Close = 6,
}

/// Resultado de uma operação de VFS.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VfsResult {
    Ok = 0,
    NotReady = 1, // storage/PMP não disponível ainda
    Denied = 2, // sem permissão PMP para o caminho
    NotFound = 3,
}

/// Requisição de VFS (cabeça do payload da `IpcMessage`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VfsReq {
    pub op: VfsOp,
    pub arg0: usize, // fd / flags / handle
    pub arg1: usize, // tamanho / offset / len
    pub arg2: usize, // modo / tempo de espera
}

/// Handler de uma mensagem IPC destinada ao servidor de VFS.
/// Em produção valida permissões PMP e acessa LittleFS/FAT32; aqui retorna NotReady.
pub fn handle_ipc(_msg: &IpcMessage) -> KernelResult<IpcMessage> {
    Err(KernelError::NotReady) // sem storage físico / sem PMP ainda
}

/// Abre um arquivo (stub).
pub fn vfs_open(_path: &str, _flags: u32) -> KernelResult<usize> {
    Err(KernelError::NotReady) // shortcut: ligar a LittleFS/FAT32 quando houver storage
}

/// Lê bytes de um arquivo (stub).
pub fn vfs_read(_fd: usize, _buf: &mut [u8]) -> KernelResult<usize> {
    Err(KernelError::NotReady) // shortcut: idem
}

/// Escreve bytes em um arquivo (stub).
pub fn vfs_write(_fd: usize, _buf: &[u8]) -> KernelResult<usize> {
    Err(KernelError::NotReady) // shortcut: idem
}

/// Estatística de um arquivo/diretório (stub).
pub fn vfs_stat(_path: &str) -> KernelResult<VfsStat> {
    Err(KernelError::NotReady) // shortcut: idem
}

/// Lista entradas de um diretório (stub).
pub fn vfs_readdir(_path: &str) -> KernelResult<VfsDirEntry> {
    Err(KernelError::NotReady) // shortcut: idem
}

/// Fecha um arquivo (stub).
pub fn vfs_close(_fd: usize) -> KernelResult<()> {
    Err(KernelError::NotReady) // shortcut: idem
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VfsStat {
    pub size: usize,
    pub is_dir: u8,
    pub flags: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VfsDirEntry {
    pub name: [u8; 32],
    pub is_dir: u8,
}
