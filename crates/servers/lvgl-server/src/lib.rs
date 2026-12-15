//! lvgl-server — servidor gráfico LVGL em espaço de usuário.
//!
//! Expõe `disp_flush_cb` e `indev_read_cb` do LVGL via IPC, conectando-se ao
//! servidor `hal-peripherals` (SPI do display / I2C do toque).
//!
//! Nesta compilação mantemos um framebuffer estático em memória (320×240,
//! RGB565) para permitir testes no QEMU sem hardware físico. Quando o
//! `hal-peripherals` estiver disponível, o flush_cb redireciona para o SPI
//! via IPC.

#![no_std]

use syscall_abi::{IpcMessage, KernelError, KernelResult, Syscall};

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

/// Resposta LVGL (cabeça do payload de retorno da `IpcMessage`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct LvglResp {
    pub result: LvglResult,
    pub arg0: usize,
    pub arg1: usize,
}

/// Dimensões do framebuffer estático (QVGA, comum em displays embarcados).
pub const FB_WIDTH: usize = 320;
pub const FB_HEIGHT: usize = 240;
pub const FB_BPP: usize = 2; // RGB565

/// Framebuffer estático (320×240×2 B = 153 600 bytes).
/// Alocado em .bss do servidor (espaço de usuário, protegido por PMP).
#[repr(align(16))]
struct Framebuffer([u8; FB_WIDTH * FB_HEIGHT * FB_BPP]);

#[link_section = ".user.bss.lvgl"]
static mut FRAMEBUFFER: Framebuffer = Framebuffer([0; FB_WIDTH * FB_HEIGHT * FB_BPP]);

/// Cor de fundo padrão (preto RGB565).
const BG_COLOR: u16 = 0x0000;

/// Inicializa o framebuffer com uma cor sólida.
#[link_section = ".user.text"]
fn fb_fill(color: u16) {
    unsafe {
        let lo = color as u8;
        let hi = (color >> 8) as u8;
        let mut i = 0;
        while i < FRAMEBUFFER.0.len() {
            FRAMEBUFFER.0[i] = lo;
            FRAMEBUFFER.0[i + 1] = hi;
            i += 2;
        }
    }
}

/// Desenha um retângulo preenchido no framebuffer.
#[link_section = ".user.text"]
fn fb_rect(x0: usize, y0: usize, x1: usize, y1: usize, color: u16) {
    unsafe {
        let lo = color as u8;
        let hi = (color >> 8) as u8;
        let y_end = y1.min(FB_HEIGHT);
        let x_end = x1.min(FB_WIDTH);
        let mut y = y0;
        while y < y_end {
            let mut x = x0;
            while x < x_end {
                let offset = (y * FB_WIDTH + x) * 2;
                FRAMEBUFFER.0[offset] = lo;
                FRAMEBUFFER.0[offset + 1] = hi;
                x += 1;
            }
            y += 1;
        }
    }
}

/// Handler de uma mensagem IPC destinada ao servidor LVGL.
/// Deserializa `LvglReq` do payload e processa a operação solicitada.
pub fn handle_ipc(msg: &IpcMessage) -> KernelResult<IpcMessage> {
    // O payload vem de outra tarefa: NUNCA decodificá-lo como LvglReq/LvglOp, pois
    // um byte de op inválido cria discriminante de enum inválido (UB em Rust).
    // Layout repr(C): op@0, arg0@Nb, arg1@2Nb, arg2@3Nb (N = size_of::<usize>()).
    let sz = core::mem::size_of::<usize>();
    let rd = |off: usize| unsafe {
        core::ptr::read_unaligned(msg.payload.as_ptr().add(off) as *const usize)
    };
    let (op, _arg0, arg1, _arg2) = (msg.payload[0], rd(sz), rd(2 * sz), rd(3 * sz));

    let resp = match op {
        1 /*DispFlush*/ => {
            // O payload IPC é a única fonte confiável: NUNCA desreferenciar arg0
            // (ponteiro no espaço do cliente) neste servidor. Pixels vêm inline
            // após o header LvglReq; um flush maior usa várias mensagens.
            let hdr = core::mem::size_of::<LvglReq>();
            let n = arg1.min(msg.payload.len() - hdr);
            if n == 0 {
                LvglResp {
                    result: LvglResult::Denied,
                    arg0: 0,
                    arg1: 0,
                }
            } else {
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        msg.payload.as_ptr().add(hdr),
                        FRAMEBUFFER.0.as_mut_ptr(),
                        n,
                    );
                }
                LvglResp {
                    result: LvglResult::Ok,
                    arg0: n,
                    arg1: 0,
                }
            }
        }
        2 /*IndevRead*/ => {
            // Sem touch físico: retorna sem dados (NotReady).
            LvglResp {
                result: LvglResult::NotReady,
                arg0: 0,
                arg1: 0,
            }
        }
        3 /*LauncherDraw*/ => {
            // Desenha o launcher inicial no framebuffer.
            lvgl_launcher_draw();
            LvglResp {
                result: LvglResult::Ok,
                arg0: FB_WIDTH,
                arg1: FB_HEIGHT,
            }
        }
        _ => LvglResp {
            result: LvglResult::Denied,
            arg0: 0,
            arg1: 0,
        },
    };

    // Escreve a resposta no payload da mensagem de retorno.
    let mut resp_msg = IpcMessage {
        src: msg.dst,
        dst: msg.src,
        payload: [0; 64],
        flags: 0,
    };
    unsafe {
        core::ptr::write_unaligned(resp_msg.payload.as_mut_ptr() as *mut LvglResp, resp);
    }
    Ok(resp_msg)
}

/// Callback de flush do display LVGL.
///
/// Copia os pixels do buffer do LVGL para o framebuffer estático.
///
/// # Safety
///
/// `buf` deve apontar para uma região de memória válida de pelo menos `len`
/// bytes, acessível pelo chamador (LVGL core). Esta funcao nao valida o
/// ponteiro além de checar null/zero; usar um ponteiro invalido eh UB.
pub unsafe fn lvgl_disp_flush_cb(buf: *const u8, len: usize) -> KernelResult<()> {
    if buf.is_null() || len == 0 {
        return Err(KernelError::Denied);
    }
    let copy_len = len.min(unsafe { FRAMEBUFFER.0.len() });
    unsafe {
        core::ptr::copy_nonoverlapping(buf, FRAMEBUFFER.0.as_mut_ptr(), copy_len);
    }
    Ok(())
}

/// Callback de leitura de dispositivo de entrada LVGL.
/// Sem touch físico nesta compilação: retorna sem dados.
pub fn lvgl_indev_read_cb(_buf: *mut u8, _len: usize) -> KernelResult<()> {
    Err(KernelError::NotReady)
}

/// Desenha o launcher inicial (grade de apps, barra de status) no framebuffer.
pub fn lvgl_launcher_draw() -> KernelResult<()> {
    unsafe {
        // Limpa a tela com azul escuro (0x001F = azul escuro em RGB565).
        fb_fill(0x001F);

        // Barra de status (topo, verde escuro).
        fb_rect(0, 0, FB_WIDTH, 24, 0x0400);

        // Grade de apps: 4 colunas × 3 linhas, ícones amarelos.
        let icon_w = 60;
        let icon_h = 60;
        let gap = 20;
        let start_x = (FB_WIDTH - (4 * icon_w + 3 * gap)) / 2;
        let start_y = 60;

        for row in 0..3 {
            for col in 0..4 {
                let x0 = start_x + col * (icon_w + gap);
                let y0 = start_y + row * (icon_h + gap);
                // Borda preta ao redor do ícone.
                fb_rect(x0, y0, x0 + icon_w, y0 + icon_h, 0xFFE0); // amarelo
                fb_rect(x0, y0, x0 + icon_w, y0 + 2, 0x0000);
                fb_rect(x0, y0, x0 + 2, y0 + icon_h, 0x0000);
                fb_rect(x0 + icon_w - 2, y0, x0 + icon_w, y0 + icon_h, 0x0000);
                fb_rect(x0, y0 + icon_h - 2, x0 + icon_w, y0 + icon_h, 0x0000);
            }
        }
    }
    Ok(())
}

/// Retorna um ponteiro para o framebuffer estático (para leitura direta).
pub fn framebuffer_ptr() -> *mut u8 {
    unsafe { FRAMEBUFFER.0.as_mut_ptr() }
}

/// Retorna o tamanho do framebuffer em bytes.
pub fn framebuffer_len() -> usize {
    unsafe { FRAMEBUFFER.0.len() }
}

/// Inicializa o servidor LVGL (chamado na criação da tarefa do servidor).
pub fn lvgl_init() -> KernelResult<()> {
    fb_fill(BG_COLOR);
    Ok(())
}

/// Invoca uma syscall via `ecall`. `a7` = número, `a0..a2` = argumentos;
/// o retorno vem em `a0`.
unsafe fn syscall(n: Syscall, a0: usize, a1: usize, a2: usize) -> usize {
    #[cfg(target_arch = "riscv32")]
    {
        let ret: usize;
        core::arch::asm!(
            "ecall",
            in("a7") n as usize,
            in("a0") a0,
            in("a1") a1,
            in("a2") a2,
            lateout("a0") ret,
            options(nostack),
        );
        ret
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        // Em host, ecall nao existe; retorna 0 (NotReady) para nao travar testes.
        let _ = (n, a0, a1, a2);
        0
    }
}

/// Entry point da tarefa servidor LVGL. Faz loop recebendo mensagens IPC
/// de qualquer origem (`src = 0`) e despachando para `handle_ipc`.
#[link_section = ".user.text"]
#[no_mangle]
pub extern "C" fn lvgl_server_entry() -> ! {
    unsafe { lvgl_init().ok() };

    loop {
        // Aguarda mensagem IPC de qualquer origem.
        let mut msg = IpcMessage {
            src: 0,
            dst: 0,
            payload: [0; 64],
            flags: 0,
        };

        let ret = unsafe { syscall(Syscall::IpcRecv, 0, &mut msg as *mut IpcMessage as usize, 0) };

        if ret == 0 {
            if let Ok(resp) = handle_ipc(&msg) {
                // Responde de volta ao remetente original.
                unsafe {
                    syscall(
                        Syscall::IpcSend,
                        msg.src,
                        &resp as *const IpcMessage as usize,
                        0,
                    );
                }
            }
        }

        // Yield para não travar a CPU entre mensagens.
        unsafe { syscall(Syscall::Yield, 0, 0, 0) };
    }
}
