//! Núcleo #![no_std] agnóstico de arquitetura.
//! Escalonador O(1) por prioridade, dispatcher de syscalls e estado das tarefas.
//! A interação com a CPU (registradores, timer, PMP/MPU, troca de contexto) fica
//! inteiramente na `trait Arch`, implementada pelas crates `arch-*`.

#![no_std]

use core::sync::atomic::{AtomicUsize, Ordering};

pub use syscall_abi::{IpcMessage, KernelError, KernelResult, Syscall};

/// Máximo de tarefas concorrentes.
/// Custo por tarefa (rv32): ~420 B em TASKS + 4 KB stack (.user.stacks)
/// + 128 B FRAMES. Com 16 tarefas: 64 KB de stacks; cabe no RAM_USER
/// (bss ~220 KB + pool 64 KB + stacks 64 KB = 348 KB de 384 KB).
/// O shim já indexa QUEUE_ITEM_SIZE[16].
pub const MAX_TASKS: usize = 16;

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

/// Região de memória para PMP por tarefa (A2).
/// `base` é inclusivo, `top` é exclusivo. Permissões R/W/X.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub base: usize,
    pub top: usize,
    pub r: bool,
    pub w: bool,
    pub x: bool,
}

#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct Task {
    pub pid: usize,
    pub state: TaskState,
    pub priority: u8,
    /// PC a restaurar no mret (ponto de entrada para tarefas novas).
    pub mepc: usize,
    /// PID do criador (dono da fila). Usado para checar permissão em `IpcRecv`.
    pub owner: usize,
    pub ticks: u64,
    /// Tick global em que a tarefa deve despertar (0 = não está dormindo).
    pub sleep_until: u64,
    /// Fila IPC de entrada (mensagens de até 64 bytes, sem alocação).
    pub ipc_head: usize,
    pub ipc_len: usize,
    pub ipc_queue: [Option<IpcMessage>; IPC_Q],
    // PMP por tarefa (A2): regiões de memória que a tarefa pode acessar em U-mode.
    pub data: Region,
    /// Subseção `.user.bss.<dono>` desta tarefa (região PMP 2). Default =
    /// `.user.bss.shared` para tarefas genéricas; servidores recebem a própria
    /// subseção via `set_bss()`.
    pub bss: Region,
    pub mmio: Region,
    /// Parâmetro pv passado na criação (a0 na entry).
    pub pv: usize,
}

impl Task {
    const fn new(pid: usize, priority: u8, entry: usize, owner: usize) -> Self {
        Self {
            pid,
            state: TaskState::Ready,
            priority,
            mepc: entry,
            ticks: 0,
            sleep_until: 0,
            owner,
            ipc_head: 0,
            ipc_len: 0,
            ipc_queue: [None; IPC_Q],
            data: Region { base: 0, top: 0, r: false, w: false, x: false },
            bss: Region { base: 0, top: 0, r: false, w: false, x: false },
            mmio: Region { base: 0, top: 0, r: false, w: false, x: false },
            pv: 0,
        }
    }}

/// Handler de saída de tarefa: chama Delete e gira se não morrer.
/// Linkado na seção .user.text (acesso de U-mode permitido via PMP).
#[link_section = ".user.text"]
#[no_mangle]
pub extern "C" fn task_exit() -> ! {
    #[cfg(target_arch = "riscv32")]
    unsafe {
        core::arch::asm!(
            "ecall",
            in("a7") Syscall::Delete as usize,
            in("a0") 0usize,
            options(nostack),
        );
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        // Em builds de host (testes), task_exit nunca é invocado de verdade;
        // apenas garante que a função não retorne.
    }
    loop {
        core::hint::spin_loop();
    }
}

static mut TASKS: [Option<Task>; MAX_TASKS] = [None; MAX_TASKS];
static mut CURRENT_PID: usize = 0;
/// PID da tarefa idle (sempre Ready). Garante que o escalonador nunca trave
/// quando nenhuma outra tarefa estiver pronta.
static mut IDLE_PID: usize = 0;
/// Tick global (incrementado a cada interrupção de timer).
static mut GLOBAL_TICK: u64 = 0;
/// Pilha alinhada a 16 B (requisito do RISC-V ABI).
#[repr(align(16))]
#[derive(Copy, Clone)]
struct Stack([usize; 1024]);

/// Pool de pilhas estático (uma por slot de tarefa, 4 KB cada, alinhado 16 B).
/// Linkado na seção .user.stacks (acesso de U-mode permitido via PMP).
#[link_section = ".user.stacks"]
static mut TASK_STACKS: [Stack; MAX_TASKS] = [Stack([0; 1024]); MAX_TASKS];
/// mepc da próxima tarefa a ser restaurado (lido pelo trap.S antes do mret).
#[no_mangle]
static mut NEXT_MEPC: usize = 0;

/// Frame de trap salvo na pilha do kernel: 30 GPRs + sp do usuário (slot 30).
/// Slot 30 guarda o sp da tarefa em U-mode, recuperado de mscratch na entrada do trap.
#[repr(C, align(16))]
#[derive(Copy, Clone)]
struct TrapFrame {
    regs: [usize; 31],
}

/// Um frame de trap por tarefa, armazenado na pilha dedicada do kernel.
/// A troca de mscratch (trap.S) alterna entre sp de usuário e sp do kernel;
/// este array guarda o estado completo de cada tarefa entre traps.
static mut FRAMES: [TrapFrame; MAX_TASKS] = [TrapFrame { regs: [0; 31] }; MAX_TASKS];
/// Total de mensagens IPC enviadas (estatística exposta ao shell via `ipc-stat`).
static IPC_SENT: AtomicUsize = AtomicUsize::new(0);
/// Valor padrão de `gp` copiado do contexto de boot (usado nos frames iniciais).
static mut DEFAULT_GP: usize = 0;
/// Valor padrão de `tp` copiado do contexto de boot (usado nos frames iniciais).
static mut DEFAULT_TP: usize = 0;

#[cfg(target_arch = "riscv32")]
extern "C" {
    /// Início da janela de usuário (depois da pilha do kernel), alinhado a 4K.
    static _suser_start: u8;
    /// Início do código de tarefas (seção .user.text), alinhado a 4K.
    static _suser_text: u8;
    /// Fim da seção .user.text (código executável de tarefas).
    static _euser_text: u8;
    /// Fim da seção .user.rodata (incluída na região PMP RX da tarefa).
    static _euser_rodata: u8;
    /// Início da seção .user.bss (dados não inicializados de tarefas/servidores).
    static _suser_bss: u8;
    /// Fim da seção .user.bss.
    static _euser_bss: u8;
    /// Início da subseção .user.bss.shared (runtime/libs — padrão de toda tarefa).
    static _suser_bss_shared: u8;
    /// Fim da subseção .user.bss.shared.
    static _euser_bss_shared: u8;
    /// Início da subseção .user.bss.vfs (FILES/OPEN_FILES/FILE_COUNT — somente vfs).
    static _suser_bss_vfs: u8;
    /// Fim da subseção .user.bss.vfs.
    static _euser_bss_vfs: u8;
    /// Início da subseção .user.bss.lvgl (FRAMEBUFFER — somente lvgl).
    static _suser_bss_lvgl: u8;
    /// Fim da subseção .user.bss.lvgl.
    static _euser_bss_lvgl: u8;
    /// Fim da RAM do kernel, definido pelo linker script.
    static _kernel_ram_end: u8;
    /// Início da RAM do kernel (fronteira inferior da memória protegida).
    static _kernel_ram_start: u8;
    /// Fim da área protegida do kernel em RAM (após .kernel.stack), 4 KiB.
    static _kernel_prot_end: u8;
}

/// Valida que um ponteiro de usuário aponta para uma região dentro dos dados
/// próprios da tarefa atual (`t.data`, normalmente sua stack). Impede que uma
/// tarefa leia/escreva na pilha de outra tarefa via IPC.
fn valid_own(ptr: usize, len: usize) -> bool {
    if ptr == 0 || ptr % 4 != 0 {
        return false;
    }
    let Some(end) = ptr.checked_add(len) else {
        return false;
    };
    unsafe {
        let me = CURRENT_PID;
        TASKS.iter().flatten().find(|t| t.pid == me).map_or(false, |t| {
            ptr >= t.data.base && end <= t.data.top
        })
    }
}

/// Valida que um ponteiro aponta para memória de usuário (não sobrepõe a RAM do kernel).
/// Primeira camada de validação antes de acessar memória via syscall.
pub fn valid_user_ptr(ptr: usize, len: usize) -> bool {
    if ptr == 0 || ptr % 4 != 0 {
        return false;
    }
    let Some(end) = ptr.checked_add(len) else {
        return false;
    };
    #[cfg(target_arch = "riscv32")]
    {
        unsafe {
            let kern_start = core::ptr::addr_of!(_kernel_ram_start) as usize;
            // _kernel_prot_end, NÃO _kernel_ram_end: no QEMU _kernel_ram_end é o
            // fim dos 64 MiB e rejeitaria stacks/bss de usuário (todo IPC morria).
            let kern_end = core::ptr::addr_of!(_kernel_prot_end) as usize;
            // Rejeita ponteiros que sobrepõem a RAM do kernel.
            if ptr < kern_end && end > kern_start {
                return false;
            }
        }
    }
    true
}

/// Define os valores padrão de `gp`/`tp` copiados do contexto de boot.
/// Chamado por `arch-riscv::RiscvArch::init()` (o kernel nunca lê registradores diretamente).
pub unsafe fn set_task_defaults(gp: usize, tp: usize) {
    DEFAULT_GP = gp;
    DEFAULT_TP = tp;
}

/// Registra uma tarefa no escalonador. Retorna o PID atribuído.
/// `entry` é o PC inicial (restaurado como `mepc` no primeiro `mret`).
pub fn add_task(priority: u8, pv: usize, entry: usize) -> KernelResult<usize> {
    unsafe {
        let slot = TASKS
            .iter()
            .position(|t| t.is_none())
            .ok_or(KernelError::NoMem)?;
        // Recicla PID pelo índice do slot: mantém PID ≤ MAX_TASKS e
        // QUEUE_ITEM_SIZE[pid-1] sempre válido (shim FreeRTOS).
        let pid = slot + 1;
        // Zera o frame do slot para não vazar registradores (a1..a7, s0..s11, t0..t6)
        // de uma tarefa anterior quando o slot é reutilizado (PID reciclado).
        FRAMES[slot] = TrapFrame { regs: [0; 31] };
        // Pilha de usuário da tarefa: sp começa abaixo do frame inicial de trap.
        let stack_top = TASK_STACKS[slot].0.as_mut_ptr().add(1024) as usize;
        let user_sp = stack_top - 32 * 4;
        // Região de dados da tarefa: toda a pilha de 4 KB alocada para ela.
        let stack_start = &TASK_STACKS[slot] as *const Stack as usize;
        let stack_end = stack_start + core::mem::size_of::<Stack>();
        // Escreve o frame inicial de trap em FRAMES[slot] (pilha do kernel).
        FRAMES[slot].regs[0] = task_exit as *const () as usize;
        FRAMES[slot].regs[1] = DEFAULT_GP;
        FRAMES[slot].regs[2] = DEFAULT_TP;
        FRAMES[slot].regs[8] = pv;
        FRAMES[slot].regs[30] = user_sp;
        let mut task = Task::new(pid, priority, entry, CURRENT_PID);
        task.data = Region { base: stack_start, top: stack_end, r: true, w: true, x: false };
        task.bss = Region { base: user_bss_shared_start(), top: user_bss_shared_end(), r: true, w: true, x: false };
        task.mmio = Region { base: 0, top: 0, r: false, w: false, x: false };
        task.pv = pv;
        TASKS[slot] = Some(task);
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

/// Define o PID da tarefa idle (sempre Ready). Chamado pelo `rust_main` após
/// criar a tarefa idle.
pub unsafe fn set_idle(pid: usize) {
    IDLE_PID = pid;
}

/// Retorna o PID da tarefa idle (sempre Ready).
pub fn idle_pid() -> usize {
    unsafe { IDLE_PID }
}

/// Retorna as 4 regiões de PMP de uma tarefa, indexadas por [código, dados, bss, mmio].
/// Usado por `Arch::apply_regions` na troca de contexto (A2).
/// Região 0: .user.rodata + .user.text (executável, somente-leitura).
/// Região 1: stack da tarefa (leitura/escrita, vindo de `t.data`).
/// Região 2: subseção `.user.bss.<dono>` da tarefa (vindo de `t.bss`).
/// Região 3: MMIO da tarefa (vindo de `t.mmio`, pode estar zerado).
pub fn task_regions(pid: usize) -> [Region; 4] {
    let empty = Region { base: 0, top: 0, r: false, w: false, x: false };
    unsafe {
        let Some(t) = TASKS.iter().flatten().find(|t| t.pid == pid) else {
            return [empty; 4];
        };
        [
            Region {
                base: user_start(),
                top: user_rodata_end(),
                r: true,
                w: false,
                x: true,
            },
            t.data,
            t.bss,
            t.mmio,
        ]
    }
}

/// Início do código de tarefas (`_suser_text`, símbolo do linker).
pub fn user_start() -> usize {
    #[cfg(target_arch = "riscv32")]
    {
        unsafe { core::ptr::addr_of!(_suser_text) as usize }
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        0
    }
}

/// Fim da seção `.user.text` (código executável de tarefas).
pub fn user_text_end() -> usize {
    #[cfg(target_arch = "riscv32")]
    {
        unsafe { core::ptr::addr_of!(_euser_text) as usize }
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        0
    }
}

/// Fim da seção `.user.rodata` (constantes/strings de tarefas).
pub fn user_rodata_end() -> usize {
    #[cfg(target_arch = "riscv32")]
    {
        unsafe { core::ptr::addr_of!(_euser_rodata) as usize }
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        0
    }
}

/// Início da subseção `.user.bss.shared` (símbolo do linker).
pub fn user_bss_shared_start() -> usize {
    #[cfg(target_arch = "riscv32")]
    {
        unsafe { core::ptr::addr_of!(_suser_bss_shared) as usize }
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        0
    }
}

/// Fim da subseção `.user.bss.shared`.
pub fn user_bss_shared_end() -> usize {
    #[cfg(target_arch = "riscv32")]
    {
        unsafe { core::ptr::addr_of!(_euser_bss_shared) as usize }
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        0
    }
}

/// Início da subseção `.user.bss.vfs` (símbolo do linker).
pub fn user_bss_vfs_start() -> usize {
    #[cfg(target_arch = "riscv32")]
    {
        unsafe { core::ptr::addr_of!(_suser_bss_vfs) as usize }
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        0
    }
}

/// Fim da subseção `.user.bss.vfs`.
pub fn user_bss_vfs_end() -> usize {
    #[cfg(target_arch = "riscv32")]
    {
        unsafe { core::ptr::addr_of!(_euser_bss_vfs) as usize }
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        0
    }
}

/// Início da subseção `.user.bss.lvgl` (símbolo do linker).
pub fn user_bss_lvgl_start() -> usize {
    #[cfg(target_arch = "riscv32")]
    {
        unsafe { core::ptr::addr_of!(_suser_bss_lvgl) as usize }
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        0
    }
}

/// Fim da subseção `.user.bss.lvgl`.
pub fn user_bss_lvgl_end() -> usize {
    #[cfg(target_arch = "riscv32")]
    {
        unsafe { core::ptr::addr_of!(_euser_bss_lvgl) as usize }
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        0
    }
}

/// Define a região MMIO de uma tarefa (ex.: janela UART para a tarefa `init`).
/// Chamado por `rust_main` após criar a tarefa init, antes da `platform` assumir.
pub unsafe fn set_mmio(pid: usize, region: Region) {
    if let Some(task) = TASKS.iter_mut().flatten().find(|t| t.pid == pid) {
        task.mmio = region;
    }
}

/// Define a subseção `.user.bss.<dono>` de uma tarefa (região PMP 2).
/// Chamado por `rust_main` após criar servidores (lvgl/vfs) para conceder
/// apenas a própria subseção de bss, não o bss inteiro.
pub unsafe fn set_bss(pid: usize, region: Region) {
    if let Some(task) = TASKS.iter_mut().flatten().find(|t| t.pid == pid) {
        task.bss = region;
    }
}

/// Retorna o slot de FRAMES para um PID válido (1..=MAX_TASKS), ou None.
fn slot_of(pid: usize) -> Option<usize> {
    if pid == 0 || pid > MAX_TASKS {
        None
    } else {
        Some(pid - 1)
    }
}

/// Salva o frame de trap completo (30 GPRs + sp do usuário) de `tf_sp` na pilha do kernel
/// para `FRAMES[pid]`. Chamado pelo `trap_handler` antes de escolher a próxima tarefa.
/// Retorna false se `pid` for inválido (0 ou > MAX_TASKS).
pub unsafe fn save_frame(pid: usize, tf_sp: usize) -> bool {
    // SAFETY: tf_sp aponta para um frame de 31 usizes válido na pilha do kernel;
    // slot_of garante que o índice esteja dentro dos limites (MAX_TASKS).
    let Some(slot) = slot_of(pid) else {
        return false;
    };
    let frame = &mut FRAMES[slot];
    for i in 0..31 {
        frame.regs[i] = core::ptr::read_unaligned((tf_sp + i * 4) as *const usize);
    }
    true
}

/// Carrega o frame de trap de `FRAMES[pid]` para o frame na pilha do kernel em `tf_sp`.
/// Chamado pelo `trap_handler` depois de escolher a próxima tarefa, antes de retornar
/// para o `trap.S` restaurar registradores e fazer `mret`.
/// Retorna false se `pid` for inválido.
pub unsafe fn load_frame(pid: usize, tf_sp: usize) -> bool {
    // SAFETY: tf_sp aponta para um frame de 31 usizes válido na pilha do kernel;
    // slot_of garante que o índice esteja dentro dos limites (MAX_TASKS).
    let Some(slot) = slot_of(pid) else {
        return false;
    };
    let frame = &FRAMES[slot];
    for i in 0..31 {
        core::ptr::write_unaligned((tf_sp + i * 4) as *mut usize, frame.regs[i]);
    }
    true
}

/// Salva o `mepc` da tarefa atual (chamado pelo `trap_handler` da arch).
pub unsafe fn save_current_mepc(mepc: usize) {
    let pid = CURRENT_PID;
    if let Some(task) = TASKS.iter_mut().flatten().find(|t| t.pid == pid) {
        task.mepc = mepc;
    }
}

/// Define o `mepc` da próxima tarefa (lido pelo `trap.S` antes do `mret`).
pub unsafe fn set_next_mepc(mepc: usize) {
    NEXT_MEPC = mepc;
}

/// Retorna o `mepc` da próxima tarefa (para o `trap.S` restaurar antes do `mret`).
pub unsafe fn next_mepc() -> usize {
    NEXT_MEPC
}

/// Envia uma mensagem IPC de até 64 bytes para a tarefa `dst` (sem alocação).
/// Carimba `msg.src` com o PID do remetente para evitar falsificação (item 10).
pub unsafe fn ipc_send(dst: usize, msg: &IpcMessage) -> KernelResult<()> {
    let src = CURRENT_PID;
    let task = TASKS
        .iter_mut()
        .flatten()
        .find(|t| t.pid == dst)
        .ok_or(KernelError::InvalidTask)?;
    if task.ipc_len >= IPC_Q {
        return Err(KernelError::NoMem);
    }
    let mut msg = *msg;
    msg.src = src;
    msg.dst = dst; // não confiar no campo dst montado pelo remetente
    let slot = (task.ipc_head + task.ipc_len) % IPC_Q;
    task.ipc_queue[slot] = Some(msg);
    task.ipc_len += 1;
    // Só acorda quem está bloqueado esperando IPC (não quem dorme por Sleep).
    if task.state == TaskState::Blocked && task.sleep_until == 0 {
        task.state = TaskState::Ready;
    }
    unsafe { IPC_SENT.fetch_add(1, Ordering::Relaxed) };
    Ok(())
}

/// Recebe a próxima mensagem IPC da fila da tarefa `src` (ou da atual se 0).
/// Não bloqueia: retorna NotReady quando a fila está vazia.
pub unsafe fn ipc_recv(src: usize, msg: &mut IpcMessage) -> KernelResult<()> {
    let pid = if src == 0 { CURRENT_PID } else { src };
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

/// Retorna o `mepc` de uma tarefa (PC a restaurar no `mret`).
pub fn task_mepc(pid: usize) -> usize {
    unsafe {
        TASKS
            .iter()
            .flatten()
            .find(|t| t.pid == pid)
            .map(|t| t.mepc)
            .unwrap_or(0)
    }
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
/// Acorda tarefas bloqueadas cujo sleep_until expirou e marca a atual como Running.
pub fn tick() {
    unsafe {
        GLOBAL_TICK += 1;
        // Desperta tarefas bloqueadas cujo sleep_until expirou.
        for t in TASKS.iter_mut().flatten() {
            if t.state == TaskState::Blocked && t.sleep_until != 0 && GLOBAL_TICK >= t.sleep_until {
                t.state = TaskState::Ready;
                t.sleep_until = 0;
            }
        }
        let pid = CURRENT_PID;
        if let Some(t) = TASKS.iter_mut().flatten().find(|t| t.pid == pid) {
            if t.state != TaskState::Blocked {
                t.state = TaskState::Running;
                t.ticks += 1;
            }
        }
    }
}

/// Bloqueia a tarefa atual até o tick `sleep_until` (ou imediatamente se 0).
pub unsafe fn block_current(sleep_until: u64) {
    let pid = CURRENT_PID;
    if let Some(t) = TASKS.iter_mut().flatten().find(|t| t.pid == pid) {
        t.state = TaskState::Blocked;
        t.sleep_until = sleep_until;
    }
}

/// Retorna o tick global atual.
pub fn global_tick() -> u64 {
    unsafe { GLOBAL_TICK }
}

/// Remove uma tarefa da tabela (chamada por task_exit / vTaskDelete).
pub unsafe fn delete_task(pid: usize) -> KernelResult<()> {
    let pid = if pid == 0 { CURRENT_PID } else { pid };
    // Nunca deletar a tarefa idle (garante escalonamento).
    if pid == idle_pid() {
        return Err(KernelError::Denied);
    }
    let slot = TASKS
        .iter()
        .position(|t| t.as_ref().map_or(false, |t| t.pid == pid))
        .ok_or(KernelError::InvalidTask)?;
    TASKS[slot] = None;
    Ok(())
}

/// Mata a tarefa atual (chamada por task_exit).
/// Marca como Zombie para limpeza ordenada pelo escalonador (evita reuso imediato do slot/PID).
pub unsafe fn kill_current() {
    let pid = CURRENT_PID;
    // A idle é a rede de segurança do escalonador: se virar Zombie, o reap em
    // schedule_next() a remove da tabela e o sistema passa a agendar mepc=0
    // para sempre (loop de faults). Monitorar via diag 'F' no boot log.
    if pid == idle_pid() {
        return;
    }
    if let Some(t) = TASKS
        .iter_mut()
        .flatten()
        .find(|t| t.pid == pid)
    {
        t.state = TaskState::Zombie;
    }
}

/// Escolhe a próxima tarefa Ready de maior prioridade com rodízio.
/// Escaneia circularmente a partir da tarefa após a atual; entre prioridades
/// iguais, escolhe a próxima na ordem circular.
pub fn schedule_next() -> usize {
    unsafe {
        // Reap Zombie: libera slots de tarefas terminadas para reuso.
        for slot in TASKS.iter_mut() {
            if slot.as_ref().map_or(false, |t| t.state == TaskState::Zombie) {
                *slot = None;
            }
        }

        // Marca a tarefa atual como Ready para poder ser reagendada.
        if let Some(t) = TASKS.iter_mut().flatten().find(|t| t.pid == CURRENT_PID) {
            if t.state == TaskState::Running {
                t.state = TaskState::Ready;
            }
        }

        let mut pids: [usize; MAX_TASKS] = [0; MAX_TASKS];
        let mut n = 0;
        for t in TASKS.iter().flatten() {
            pids[n] = t.pid;
            n += 1;
        }
        if n == 0 {
            return idle_pid();
        }

        // Posição da tarefa atual na lista circular.
        let mut start = 0;
        for i in 0..n {
            if pids[i] == CURRENT_PID {
                start = i;
                break;
            }
        }

        // Primeira passagem: encontra a maior prioridade entre Ready.
        let mut best_prio: Option<u8> = None;
        for offset in 1..=n {
            let pid = pids[(start + offset) % n];
            if let Some(t) = TASKS.iter().flatten().find(|t| t.pid == pid) {
                if t.state == TaskState::Ready {
                    let higher = match best_prio {
                        None => true,
                        Some(p) => t.priority > p,
                    };
                    if higher {
                        best_prio = Some(t.priority);
                    }
                }
            }
        }

        // Segunda passagem: entre as de melhor prioridade, escolhe a primeira
        // na ordem circular após a atual.
        let mut best_pid = CURRENT_PID;
        for offset in 1..=n {
            let pid = pids[(start + offset) % n];
            if let Some(t) = TASKS.iter().flatten().find(|t| t.pid == pid) {
                if t.state == TaskState::Ready && best_prio.map_or(false, |p| t.priority == p) {
                    best_pid = pid;
                    break;
                }
            }
        }
        if best_prio.is_none() {
            return idle_pid();
        }
        if let Some(t) = TASKS.iter_mut().flatten().find(|t| t.pid == best_pid) {
            t.state = TaskState::Running;
        }
        best_pid
    }
}

/// Dispatcher de syscalls invocado pelo `trap_handler` da arch.
/// `syscall` é o número da syscall; `a0..a2` os três primeiros argumentos.
pub fn syscall_handler(syscall: Syscall, a0: usize, a1: usize, a2: usize) -> usize {
    match syscall {
        Syscall::Yield => 0, // a troca de contexto é feita pelo trap_handler
        Syscall::Sleep => {
            if a0 == 0 {
                0
            } else {
                unsafe { block_current(global_tick().wrapping_add(a0 as u64)) };
                0
            }
        }
        Syscall::Spawn => {
            // Em rv32 o entry precisa estar dentro de .user.text; sem isto uma
            // tarefa spawna código em qualquer endereço par (inclusive kernel).
            #[cfg(target_arch = "riscv32")]
            let entry_ok = a2 >= user_start() && a2 < user_text_end() && a2 % 2 == 0;
            #[cfg(not(target_arch = "riscv32"))]
            let entry_ok = a2 != 0 && a2 % 2 == 0;
            if !entry_ok {
                return 0;
            }
            match add_task(a1 as u8, a0, a2) {
                Ok(pid) => pid,
                Err(_) => 0,
            }
        }
        Syscall::IpcSend => {
            if !valid_user_ptr(a1, core::mem::size_of::<IpcMessage>())
                || !valid_own(a1, core::mem::size_of::<IpcMessage>())
            {
                return KernelError::Denied as usize;
            }
            let dst = a0;
            let msg = unsafe { core::ptr::read_unaligned(a1 as *const IpcMessage) };
            match unsafe { ipc_send(dst, &msg) } {
                Ok(()) => 0,
                Err(e) => e as usize,
            }
        }
        Syscall::IpcRecv => {
            if !valid_user_ptr(a1, core::mem::size_of::<IpcMessage>())
                || !valid_own(a1, core::mem::size_of::<IpcMessage>())
            {
                return KernelError::Denied as usize;
            }
            // Só lê da própria caixa (src==0), de quem me criou (filha) ou de si mesmo.
            let me = unsafe { CURRENT_PID };
            let allowed = a0 == 0
                || a0 == me
                || unsafe { TASKS.iter().flatten().any(|t| t.pid == a0 && t.owner == me) };
            if !allowed {
                return KernelError::Denied as usize;
            }
            let mut msg = IpcMessage {
                src: 0,
                dst: 0,
                payload: [0; 64],
                flags: 0,
            };
            match unsafe { ipc_recv(a0, &mut msg) } {
                Ok(()) => {
                    unsafe { core::ptr::write_unaligned(a1 as *mut IpcMessage, msg) };
                    0
                }
                Err(e) => e as usize,
            }
        }
        Syscall::IpcCall => KernelError::NotReady as usize,
        Syscall::IrqBind => KernelError::NotReady as usize,
        Syscall::Invalid => KernelError::Denied as usize,
        Syscall::GetTickCount => global_tick() as usize,
        Syscall::Delete => {
            // Só a própria tarefa ou quem a criou pode deletá-la (a idle já é
            // protegida em delete_task). Sem isto qualquer tarefa matava servidores.
            let me = unsafe { CURRENT_PID };
            let allowed = a0 == 0 || a0 == me
                || unsafe { TASKS.iter().flatten().any(|t| t.pid == a0 && t.owner == me) };
            if !allowed {
                return KernelError::Denied as usize;
            }
            match unsafe { delete_task(a0) } {
                Ok(()) => 0,
                Err(e) => e as usize,
            }
        }
    }
}

/// Interface do microkernel com a CPU alvo.
/// Implementada por `arch-riscv` / `arch-arm`; o `kernel/` nunca toca registradores.
pub mod arch {
    use crate::Region;

    pub trait Arch {
        fn init();
        /// Salva o contexto da tarefa atual e restaura o da próxima.
        /// Nunca retorna normalmente (o fluxo segue na próxima tarefa).
        unsafe fn context_switch(_current_sp: *mut usize, next_sp: usize);
        fn set_timer(ticks: u64);
        /// Habilita interrupções de máquina (MTIE + MPIE) uma única vez.
        fn enable_interrupts();
        fn configure_pmp();
        /// Configura PMP para as 4 regiões de uma tarefa (8 entradas PMP:
        /// 4 pares base-OFF + TOR). Chamado na troca de contexto (A2).
        fn apply_regions(regions: &[Region; 4]);
        /// Transição para User Mode (RISC-V: mstatus.MPP = U, mepc = entry, mret).
        unsafe fn enter_user_mode(entry: usize, sp: usize);
        fn idle();
    }
}
