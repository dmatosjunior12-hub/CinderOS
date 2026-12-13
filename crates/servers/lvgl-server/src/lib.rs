//! lvgl-server — servidor gráfico LVGL em espaço de usuário.
//!
//! Expõe `disp_flush_cb` e `indev_read_cb` do LVGL via IPC, conectando-se ao
//! servidor `hal-peripherals` (SPI do display / I2C do toque). O LVGL real e
//! o framebuffer físico são stubs nesta compilação.

#![no_std]

use syscall_abi::{IpcMessage, KernelError, KernelResult};

/// Operação do servidor LVGL transportada no payload de uma `IpcMessage`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LvglOp {
    DispFlush = 1,
    IndevRead = 2,
    LauncherDraw = 3,
}

/// Resultado de uma operação LVGL.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LvglResult {
    Ok = 0,
    NotReady = 1, // LVGL/display não disponível ainda
    Denied = 2,
}

/// Requisição LVGL (cabeça do payload da `IpcMessage`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct LvglReq {
    pub op: LvglOp,
    pub arg0: usize, // buffer / display / dispositivo
    pub arg1: usize, // comprimento / área / valor
    pub arg2: usize, // flags / tempo de espera
}

/// Handler de uma mensagem IPC destinada ao servidor LVGL.
/// Em produção conecta `disp_flush_cb`/`indev_read_cb` ao `hal-peripherals`; aqui retorna NotReady.
pub fn handle_ipc(_msg: &IpcMessage) -> KernelResult<IpcMessage> {
    Err(KernelError::NotReady) // sem LVGL / sem display físico ainda
}

/// Callback de flush do display LVGL (stub).
pub fn lvgl_disp_flush_cb(_buf: *const u8, _len: usize) -> KernelResult<()> {
    Err(KernelError::NotReady) // shortcut: ligar ao SPI do display via hal-peripherals
}

/// Callback de leitura de dispositivo de entrada LVGL (stub).
pub fn lvgl_indev_read_cb(_buf: *mut u8, _len: usize) -> KernelResult<()> {
    Err(KernelError::NotReady) // shortcut: ligar ao toque/botões via hal-peripherals
}

/// Desenha o launcher inicial (grade de apps, barra de status) (stub).
pub fn lvgl_launcher_draw() -> KernelResult<()> {
    Err(KernelError::NotReady) // shortcut: integrar LVGL real quando houver dependência
}
