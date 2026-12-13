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
}

impl Task {
    const fn new(pid: usize, priority: u8, sp: usize) -> Self {
        Self {
            pid,
            state: TaskState::Ready,
            priority,
            sp,
            ticks: 0,
        }
    }
}

static NEXT_PID: AtomicUsize = AtomicUsize::new(1);

static mut TASKS: [Option<Task>; MAX_TASKS] = [None; MAX_TASKS];
static mut CURRENT_PID: usize = 0;
static mut NEXT_SP: usize = 0;

/// Registra uma tarefa no escalonador. Retorna o PID atribuído.
pub fn add_task(priority: u8, sp: usize) -> KernelResult<usize> {
    unsafe {
        let pid = NEXT_PID.fetch_add(1, Ordering::Relaxed);
        if pid >= MAX_TASKS {
            return Err(KernelError::NoMem);
        }
        let slot = TASKS.iter().position(|t| t.is_none()).ok_or(KernelError::NoMem)?;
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
    if let Some(task) = TASKS.iter_mut().find(|t| {
        t.map(|t| t.pid == pid).unwrap_or(false)
    }) {
        task.unwrap().sp = sp;
    }
}

/// Retorna o stack pointer de uma tarefa (usado para restaurar o contexto).
pub fn task_sp(pid: usize) -> usize {
    unsafe {
        TASKS.iter()
            .find(|t| t.map(|t| t.pid == pid).unwrap_or(false))
            .map(|t| t.unwrap().sp)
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

/// Avança um tick do timer (chamado pelo `trap_handler` na interrupção de timer).
pub fn tick() {
    unsafe {
        if let Some(t) = TASKS.iter_mut().find(|t| {
            t.map(|t| t.state == TaskState::Running && t.pid == CURRENT_PID)
                .unwrap_or(false)
        }) {
            t.unwrap().ticks += 1;
        }
    }
}

/// Escolhe a próxima tarefa Ready de maior prioridade (round-robin simplificado).
pub fn schedule_next() -> usize {
    unsafe {
        let mut best: Option<usize> = None;
        for t in TASKS.iter().flatten() {
            if t.state == TaskState::Ready {
                best = match best {
                    None => Some(t.pid),
                    Some(pid) => {
                        let cur_higher = TASKS
                            .iter()
                            .flatten()
                            .find(|x| x.pid == pid)
                            .map(|cur| t.priority > cur.priority)
                            .unwrap_or(false);
                        if cur_higher {
                            Some(t.pid)
                        } else {
                            Some(pid)
                        }
                    }
                };
            }
        }
        best.unwrap_or(CURRENT_PID)
    }
}

/// Dispatcher de syscalls invocado pelo `trap_handler` da arch.
/// `syscall` é o número da syscall; `a0..a2` os três primeiros argumentos.
pub fn syscall_handler(syscall: Syscall, a0: usize, a1: usize, a2: usize) -> usize {
    match syscall {
        Syscall::Yield => 0, // a troca de contexto é feita pelo trap_handler
        Syscall::Sleep => {
            let _ = a0;
            0
        }
        Syscall::Spawn => {
            let _ = (a0, a1, a2);
            KernelError::NotReady as usize
        }
        Syscall::IpcSend => {
            let _ = (a0, a1, a2);
            KernelError::NotReady as usize
        }
        Syscall::IpcRecv => KernelError::NotReady as usize,
        Syscall::IpcCall => KernelError::NotReady as usize,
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
