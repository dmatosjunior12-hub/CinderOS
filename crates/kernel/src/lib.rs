//! Núcleo #![no_std] agnóstico de arquitetura.
//! Escalonador O(1) por prioridade, dispatcher de syscalls e estado das tarefas.
//! A interação com a CPU (registradores, timer, PMP/MPU, troca de contexto) fica
//! inteiramente na `trait Arch`, implementada pelas crates `arch-*`.

#![no_std]

use core::sync::atomic::{AtomicUsize, Ordering};

pub use syscall_abi::{KernelError, KernelResult, Syscall, IpcMessage};

/// Máximo de tarefas concorrentes (kernels pequenos, memória limitada).
pub const MAX_TASKS: usize = 8;

/// Tick do escalonador em ms.
pub const TICK_MS: u64 = 10;

/// Capacidade da fila IPC de cada tarefa (mensagens de até 64 bytes, sem alocação).
pub const IPC_Q: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TaskState {
    Ready = 0,
    Running = 1,
    Blocked = 2,
    Zombie = 3,
}

#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct Task {
    pub pid: usize,
    pub state: TaskState,
    pub priority: u8,
    /// Stack pointer da tarefa (salvo/restaurado a cada troca de contexto).
    pub sp: usize,
    pub ticks: u64,
    /// Fila IPC de entrada (mensagens de até 64 bytes, sem alocação).
    pub ipc_head: usize,
    pub ipc_len: usize,
    pub ipc_queue: [Option<IpcMessage>; IPC_Q],
}

impl Task {
    const fn new(pid: usize, priority: u8, sp: usize) -> Self {
        Self {
            pid,
            state: TaskState::Ready,
            priority,
            sp,
            ticks: 0,
            ipc_head: 0,
            ipc_len: 0,
            ipc_queue: [None; IPC_Q],
        }
    }
}

static NEXT_PID: AtomicUsize = AtomicUsize::new(1);

static mut TASKS: [Option<Task>; MAX_TASKS] = [None; MAX_TASKS];
static mut CURRENT_PID: usize = 0;
static mut NEXT_SP: usize = 0;
/// Total de mensagens IPC enviadas (estatística exposta ao shell via `ipc-stat`).
static mut IPC_SENT: AtomicUsize = AtomicUsize::new(0);

/// Registra uma tarefa no escalonador. Retorna o PID atribuído.
pub fn add_task(priority: u8, sp: usize) -> KernelResult<usize> {
    unsafe {
        let slot = TASKS.iter().position(|t| t.is_none()).ok_or(KernelError::NoMem)?;
        let pid = NEXT_PID.load(Ordering::Relaxed);
        if pid > MAX_TASKS {
            return Err(KernelError::NoMem);
        }
        NEXT_PID.store(pid + 1, Ordering::Relaxed);
        TASKS[slot] = Some(Task::new(pid, priority, sp));
        Ok(pid)
    }
}

/// Retorna o PID da tarefa em execução.
pub fn current_pid() -> usize {
    unsafe { CURRENT_PID }
}

/// Define o PID da tarefa em execução (chamado pelo `trap_handler` da arch).
pub unsafe fn set_current_pid(pid: usize) {
    CURRENT_PID = pid;
}

/// Salva o stack pointer da tarefa atual (chamado pelo `trap_handler` da arch).
pub unsafe fn save_current_sp(sp: usize) {
    let pid = CURRENT_PID;
    if let Some(task) = TASKS.iter_mut().flatten().find(|t| t.pid == pid) {
        task.sp = sp;
    }
}

/// Envia uma mensagem IPC de até 64 bytes para a tarefa `dst` (sem alocação).
pub unsafe fn ipc_send(dst: usize, msg: &IpcMessage) -> KernelResult<()> {
    let task = TASKS
        .iter_mut()
        .flatten()
        .find(|t| t.pid == dst)
        .ok_or(KernelError::InvalidTask)?;
    if task.ipc_len >= IPC_Q {
        return Err(KernelError::NoMem);
    }
    let slot = (task.ipc_head + task.ipc_len) % IPC_Q;
    task.ipc_queue[slot] = Some(*msg);
    task.ipc_len += 1;
    task.state = TaskState::Ready;
    unsafe { IPC_SENT.fetch_add(1, Ordering::Relaxed) };
    Ok(())
}

/// Recebe a próxima mensagem IPC da fila da tarefa atual.
pub unsafe fn ipc_recv(_src: usize, msg: &mut IpcMessage) -> KernelResult<()> {
    let pid = CURRENT_PID;
    let task = TASKS
        .iter_mut()
        .flatten()
        .find(|t| t.pid == pid)
        .ok_or(KernelError::InvalidTask)?;
    if task.ipc_len == 0 {
        return Err(KernelError::NotReady);
    }
    *msg = task.ipc_queue[task.ipc_head].ok_or(KernelError::NotReady)?;
    task.ipc_queue[task.ipc_head] = None;
    task.ipc_head = (task.ipc_head + 1) % IPC_Q;
    task.ipc_len -= 1;
    Ok(())
}

/// Retorna o stack pointer de uma tarefa (usado para restaurar o contexto).
pub fn task_sp(pid: usize) -> usize {
    unsafe {
        TASKS.iter()
            .flatten()
            .find(|t| t.pid == pid)
            .map(|t| t.sp)
            .unwrap_or(0)
    }
}

/// Define o próximo stack pointer a ser restaurado (usado por `context_switch`).
pub unsafe fn set_next_sp(sp: usize) {
    NEXT_SP = sp;
}

/// Retorna o próximo stack pointer a restaurar.
pub unsafe fn next_sp() -> usize {
    NEXT_SP
}

/// Retorna o total de mensagens IPC enviadas (estatística para `ipc-stat`).
pub fn ipc_stat_sent() -> usize {
    unsafe { IPC_SENT.load(Ordering::Relaxed) }
}

/// Itera sobre todas as tarefas vivas (estatística para `ps`).
pub fn for_each_task<F>(mut f: F)
where
    F: FnMut(&Task),
{
    unsafe {
        for t in TASKS.iter().flatten() {
            f(t);
        }
    }
}

/// Avança um tick do timer (chamado pelo `trap_handler` na interrupção de timer).
pub fn tick() {
    unsafe {
        let pid = CURRENT_PID;
        if let Some(t) = TASKS
            .iter_mut()
            .flatten()
            .find(|t| t.pid == pid && t.state == TaskState::Running)
        {
            t.ticks += 1;
        }
    }
}

/// Escolhe a próxima tarefa Ready de maior prioridade (primeiro em caso de empate).
pub fn schedule_next() -> usize {
    unsafe {
        let mut best_pid = CURRENT_PID;
        let mut best_prio: Option<u8> = None;
        for t in TASKS.iter().flatten() {
            if t.state == TaskState::Ready {
                let higher = match best_prio {
                    None => true,
                    Some(p) => t.priority > p,
                };
                if higher {
                    best_prio = Some(t.priority);
                    best_pid = t.pid;
                }
            }
        }
        best_pid
    }
}

/// Dispatcher de syscalls invocado pelo `trap_handler` da arch.
/// `syscall` é o número da syscall; `a0..a2` os três primeiros argumentos.
pub fn syscall_handler(syscall: Syscall, a0: usize, a1: usize, _a2: usize) -> usize {
    match syscall {
        Syscall::Yield => 0, // a troca de contexto é feita pelo trap_handler
        Syscall::Sleep => {
            let _ = a0;
            0
        }
        Syscall::Spawn => match add_task(a1 as u8, a0) {
            Ok(pid) => pid, // PID 0 nunca é atribuído (NEXT_PID começa em 1)
            Err(_) => 0,    // 0 = falha, inequívoco
        },
        Syscall::IpcSend => {
            let dst = a0;
            // SAFETY: esqueleto single-address-space; o caller é dono do ponteiro
            // e a validação PMP do endereço de usuário fica para o arch concreto.
            let msg = unsafe { core::ptr::read_unaligned(a1 as *const IpcMessage) };
            match unsafe { ipc_send(dst, &msg) } {
                Ok(()) => 0,
                Err(e) => e as usize,
            }
        }
        Syscall::IpcRecv => {
            let mut msg = IpcMessage {
                src: 0,
                dst: 0,
                payload: [0; 64],
                flags: 0,
            };
            match unsafe { ipc_recv(a0, &mut msg) } {
                Ok(()) => {
                    // SAFETY: mesmo pressuposto de single-address-space acima.
                    unsafe { core::ptr::write_unaligned(a1 as *mut IpcMessage, msg) };
                    0
                }
                Err(e) => e as usize,
            }
        }
        Syscall::IpcCall => KernelError::NotReady as usize, // síncrono (rendezvous) pendente
        Syscall::IrqBind => KernelError::NotReady as usize,
    }
}

/// Interface do microkernel com a CPU alvo.
/// Implementada por `arch-riscv` / `arch-arm`; o `kernel/` nunca toca registradores.
pub mod arch {
    pub trait Arch {
        fn init();
        /// Salva o contexto da tarefa atual e restaura o da próxima.
        /// Nunca retorna normalmente (o fluxo segue na próxima tarefa).
        unsafe fn context_switch(_current_sp: *mut usize, next_sp: usize);
        fn set_timer(ticks: u64);
        fn configure_pmp();
        /// Transição para User Mode (RISC-V: mstatus.MPP = U, mret).
        unsafe fn enter_user_mode(entry: usize, sp: usize);
        fn idle();
    }
}
