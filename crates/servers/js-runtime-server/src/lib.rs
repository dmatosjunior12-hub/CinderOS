//! js-runtime-server — interpretador JavaScript em espaço de usuário.
//!
//! Executa scripts `.js` (Bruce Firmware) e pacotes `app.json` + `main.js`
//! (KryonOS) expondo bindings `require("display")`, `require("storage")`,
//! `require("wifi")`, `require("gpio")`, `require("keyboard")`,
//! `require("dialog")` que redirecionam para servidores LVGL, VFS, Rede e
//! hal-peripherals via IPC. O motor JS real (QuickJS/Duktape) é stub nesta
//compilação (`#![no_std]`, sem dependência externa).

#![no_std]

use syscall_abi::{IpcMessage, KernelError, KernelResult};

/// Operação do runtime JS transportada no payload de uma `IpcMessage`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsOp {
    /// Avalia um trecho de JS (código no payload, resultado em saída).
    Eval = 1,
    /// Carrega um módulo nativo (`require("display")`, etc.).
    Require = 2,
    /// Invoca uma função exportada de um módulo já carregado.
    Call = 3,
    /// Força coleta de lixo do motor JS.
    GarbageCollect = 4,
}

/// Resultado de uma operação JS.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsResult {
    Ok = 0,
    NotReady = 1,    // motor JS não disponível ainda
    Denied = 2,      // permissão PMP negada para o script
    ScriptError = 3, // exceção de tempo de execução JS
}

/// Requisição JS (cabeça do payload da `IpcMessage`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct JsReq {
    pub op: JsOp,
    pub arg0: usize, // handle do script / módulo / função
    pub arg1: usize, // tamanho do buffer / comprimento de args
    pub arg2: usize, // flags / tempo de espera / offset
}

/// Handler de uma mensagem IPC destinada ao servidor JS.
/// Em produção conecta ao motor QuickJS/Duktape; aqui retorna NotReady.
pub fn handle_ipc(_msg: &IpcMessage) -> KernelResult<IpcMessage> {
    Err(KernelError::NotReady) // sem motor JS vinculado ainda
}

/// Avalia um script JS (stub).
pub fn js_eval(_script: &str) -> KernelResult<JsResult> {
    Err(KernelError::NotReady) // shortcut: vincular QuickJS/Duktape quando houver dep
}

/// Carrega um módulo nativo via `require(...)` (stub).
pub fn js_require(_module: &str) -> KernelResult<usize> {
    Err(KernelError::NotReady) // shortcut: idem
}

/// Invoca uma função exportada de um módulo carregado (stub).
pub fn js_call(_handle: usize, _args: &[usize]) -> KernelResult<JsResult> {
    Err(KernelError::NotReady) // shortcut: idem
}

/// Força coleta de lixo (stub).
pub fn js_gc() -> KernelResult<()> {
    Err(KernelError::NotReady) // shortcut: idem
}

/// ---------------------------------------------------------------------------
/// Ponte de APIs Bruce Firmware
/// ---------------------------------------------------------------------------

/// require("display") — operações de display LVGL via IPC.
pub fn js_bridge_display(_op: u8, _arg0: usize, _arg1: usize) -> KernelResult<JsResult> {
    Err(KernelError::NotReady) // shortcut: ligar ao lvgl-server via IPC
}

/// require("storage") — operações de arquivos VFS via IPC.
pub fn js_bridge_storage(_op: u8, _arg0: usize, _arg1: usize) -> KernelResult<JsResult> {
    Err(KernelError::NotReady) // shortcut: ligar ao vfs-server via IPC
}

/// require("wifi") — operações de rede via IPC.
pub fn js_bridge_wifi(_op: u8, _arg0: usize, _arg1: usize) -> KernelResult<JsResult> {
    Err(KernelError::NotReady) // shortcut: ligar ao net-server via IPC
}

/// require("gpio") — operações de GPIO via hal-peripherals IPC.
pub fn js_bridge_gpio(_op: u8, _arg0: usize, _arg1: usize) -> KernelResult<JsResult> {
    Err(KernelError::NotReady) // shortcut: ligar ao hal-peripherals via IPC
}

/// require("keyboard") — leitura de eventos de entrada via IPC.
pub fn js_bridge_keyboard(_op: u8, _arg0: usize, _arg1: usize) -> KernelResult<JsResult> {
    Err(KernelError::NotReady) // shortcut: ligar ao lvgl-server/indev via IPC
}

/// require("dialog") — caixas de diálogo/alertas via IPC.
pub fn js_bridge_dialog(_op: u8, _arg0: usize, _arg1: usize) -> KernelResult<JsResult> {
    Err(KernelError::NotReady) // shortcut: ligar ao lvgl-server via IPC
}

/// ---------------------------------------------------------------------------
/// Adaptador de manifesto KryonOS (app.json + main.js)
/// ---------------------------------------------------------------------------

/// Lê e parseia um `app.json` do diretório `/apps/kryonos/` (stub).
pub fn kryonos_read_app_json(_path: &str) -> KernelResult<KryonosAppMeta> {
    Err(KernelError::NotReady) // shortcut: ligar ao vfs-server para ler o arquivo
}

/// Carrega e executa o `main.js` referenciado pelo manifesto (stub).
pub fn kryonos_load_main_js(_app_id: usize) -> KernelResult<JsResult> {
    Err(KernelError::NotReady) // shortcut: js_eval + js_require via IPC
}

/// Metadados de um app KryonOS (cabeça do `app.json`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct KryonosAppMeta {
    pub app_id: usize,
    pub main_js_offset: usize, // offset no VFS onde começa o main.js
    pub main_js_len: usize,
    pub display_width: u16,
    pub display_height: u16,
    pub flags: u32,
}
