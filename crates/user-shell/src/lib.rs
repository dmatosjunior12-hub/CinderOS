//! user-shell — shell serial de diagnóstico.
//!
//! Comandos: `ps`, `free`, `ipc-stat`, `help`. Escreve a saída num buffer
//! fornecido pelo chamador (sem alocação; `#![no_std]`). A escrita real no
//! UART passa por `hal-peripherals` (stub sem hardware nesta compilação).

#![no_std]

use kernel::{for_each_task, ipc_stat_sent, Task, TaskState};

/// Escreve `s` no buffer de saída.
fn append(out: &mut [u8], len: &mut usize, s: &str) {
    let b = s.as_bytes();
    let n = b.len().min(out.len().saturating_sub(*len));
    out[*len..*len + n].copy_from_slice(&b[..n]);
    *len += n;
}

/// Escreve um `usize` em decimal no buffer de saída.
fn write_usize(out: &mut [u8], len: &mut usize, mut n: usize) {
    if n == 0 {
        append(out, len, "0");
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    while n > 0 {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    append(out, len, core::str::from_utf8(&buf[i..]).unwrap());
}

/// Escreve um `char` (UTF-8) no buffer de saída.
fn append_char(out: &mut [u8], len: &mut usize, c: char) {
    let mut buf = [0u8; 4];
    append(out, len, c.encode_utf8(&mut buf));
}

/// Escreve uma linha no buffer de saída.
fn line(out: &mut [u8], len: &mut usize, s: &str) {
    append(out, len, s);
    append(out, len, "\n");
}

/// Uma letra que resume o estado da tarefa.
fn state_letter(t: &Task) -> char {
    match t.state {
        TaskState::Ready => 'R',
        TaskState::Running => 'r',
        TaskState::Blocked => 'B',
        TaskState::Zombie => 'Z',
    }
}

/// Executa um comando de shell gravando a saída em `out`.
/// Retorna o número de bytes gravados.
pub fn shell_exec(cmd: &str, out: &mut [u8]) -> usize {
    let mut len: usize = 0;
    let cmd = cmd.trim();

    match cmd {
        "ps" => {
            line(out, &mut len, "pid estado prioridade");
            for_each_task(|t| {
                write_usize(out, &mut len, t.pid);
                append(out, &mut len, "  ");
                append_char(out, &mut len, state_letter(t));
                append(out, &mut len, "       ");
                write_usize(out, &mut len, t.priority as usize);
                line(out, &mut len, "");
            });
        }
        "free" => {
            // shortcut: valores espelham memory.x; ler do linker script quando houver suporte.
            line(out, &mut len, "memoria (bytes):");
            append(out, &mut len, "  RAM_KERNEL  = ");
            write_usize(out, &mut len, 32 * 1024);
            line(out, &mut len, "");
            append(out, &mut len, "  RAM_USER    = ");
            write_usize(out, &mut len, 384 * 1024);
            line(out, &mut len, "");
        }
        "ipc-stat" => {
            line(out, &mut len, "estatisticas IPC:");
            append(out, &mut len, "  mensagens enviadas = ");
            write_usize(out, &mut len, ipc_stat_sent());
            line(out, &mut len, "");
        }
        "help" | "?" => {
            line(out, &mut len, "comandos: ps, free, ipc-stat, help");
        }
        _ => {
            line(out, &mut len, "comando desconhecido");
        }
    }

    len
}
