//! freertos-shim — camada de compatibilidade FreeRTOS sobre syscalls do microkernel.
//!
//! Cada símbolo `#[no_mangle] extern "C"` traduz uma chamada da API C do
//! FreeRTOS (`xTaskCreate`, `vTaskDelay`, filas, semáforos) diretamente para
//! syscalls (`ecall`) do microkernel. Roda em espaço de usuário e não toca
//! registradores de CPU — toda interação com o kernel passa por syscall.

#![no_std]

use core::ffi::{c_char, c_void};

use syscall_abi::{IpcMessage, Syscall};

/// Resultado de chamadas FreeRTOS (`pdPASS = 1`, `pdFAIL = 0`).
pub type BaseType_t = i32;
pub const pdPASS: BaseType_t = 1;
pub const pdFAIL: BaseType_t = 0;

/// Identificadores opacos (endereços/descritores resolvidos em tempo de execução).
pub type TaskHandle_t = *mut c_void;
pub type QueueHandle_t = *mut c_void;
pub type SemaphoreHandle_t = *mut c_void;
pub type TickType_t = u32;
pub type UBaseType_t = u32;
pub type TaskFunction_t = extern "C" fn(*mut c_void);

/// Faixa de payload de uma mensagem IPC (mesma de `kernel::IPC_Q`/`IpcMessage`).
const IPC_PAYLOAD: usize = 64;

/// Contador estático de descritores de fila (item 11: não retornar NULL).
static mut NEXT_QUEUE_ID: usize = 1;
/// Tamanho do item por descritor de fila (índice = ID − 1). Máx. 16 filas.
static mut QUEUE_ITEM_SIZE: [usize; 16] = [0; 16];

/// Invoca uma syscall via `ecall`. `a7` = número, `a0..a2` = argumentos;
/// o retorno vem em `a0` (o trap handler escreve o valor no slot `a0` do
/// frame do usuário antes de restaurar os registradores).
#[inline(always)]
unsafe fn syscall(n: Syscall, a0: usize, a1: usize, a2: usize) -> usize {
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

/// Cria uma tarefa. Mapeia para `SYS_SPAWN` (`a0` = stack/sp, `a1` = prioridade).
/// O endereço de entrada da tarefa (`px_task_code`) é de responsabilidade do
/// arch ao montar o frame inicial (User Mode ainda é stub em `arch-riscv`).
#[no_mangle]
pub extern "C" fn xTaskCreate(
    px_task_code: TaskFunction_t,
    _pc_name: *const c_char,
    _us_stack_depth: u32,
    _pv_parameters: *mut c_void,
    ux_priority: UBaseType_t,
    px_created_task: *mut TaskHandle_t,
) -> BaseType_t {
    // `px_task_code` é o ponto de entrada da tarefa; passa como `entry` (a2)
    // para que o kernel configure `mepc` e o `mret` volte para aqui.
    let ret = unsafe {
        syscall(Syscall::Spawn, 0, ux_priority as usize, px_task_code as usize)
    };
    let ok = ret != 0;
    if ok && !px_created_task.is_null() {
        unsafe { *px_created_task = ret as *mut c_void };
    }
    if ok {
        pdPASS
    } else {
        pdFAIL
    }
}

/// Apaga uma tarefa.
/// Atalho: não há `SYS_Delete` no ABI de syscalls ainda; a limpeza de stack e
/// contexto depende do arch + PMP concreto. `shortcut: adicionar SYS_Delete
/// quando o escalonador precisar realmente destruir tarefas.`
#[no_mangle]
pub extern "C" fn vTaskDelete(_x_task_to_delete: TaskHandle_t) {
    let _ = ();
}

/// Atraso de ticks. Mapeia para `SYS_SLEEP` (`a0` = ticks).
#[no_mangle]
pub extern "C" fn vTaskDelay(x_ticks_to_delay: TickType_t) {
    unsafe {
        syscall(Syscall::Sleep, x_ticks_to_delay as usize, 0, 0)
    };
}

/// Contador de ticks do sistema.
/// Atalho: não há `SYS_GetTickCount` no ABI ainda. `shortcut: adicionar
/// SYS_GetTickCount quando o timer do kernel for programado (set_timer).`
#[no_mangle]
pub extern "C" fn xTaskGetTickCount() -> TickType_t {
    0
}

/// Cria uma fila. O descritor é o identificador usado em `xQueueGenericSend`
/// / `xQueueReceive` (no esqueleto, mapeado para um destino IPC).
/// Retorna descritor não-nulo (item 11). `shortcut: implementar um servidor
/// de filas (ou reusar tarefas como filas) quando filas de usuário forem
/// necessárias.`
#[no_mangle]
pub extern "C" fn xQueueGenericCreate(
    _ux_queue_length: UBaseType_t,
    ux_item_size: u32,
    _uc_queue_type: u8,
) -> QueueHandle_t {
    unsafe {
        let id = NEXT_QUEUE_ID;
        if (id - 1) < QUEUE_ITEM_SIZE.len() {
            QUEUE_ITEM_SIZE[id - 1] = ux_item_size as usize;
        }
        NEXT_QUEUE_ID = id + 1;
        id as *mut c_void
    }
}

/// Envia um item para uma fila. Mapeia para `SYS_IPC_SEND`: o descritor da
/// fila é interpretado como destino (PID da tarefa/servidor de fila).
#[no_mangle]
pub extern "C" fn xQueueGenericSend(
    x_queue: QueueHandle_t,
    pv_item_to_queue: *const c_void,
    _x_ticks_to_wait: TickType_t,
    _x_copy_position: BaseType_t,
) -> BaseType_t {
    if x_queue.is_null() || pv_item_to_queue.is_null() {
        return pdFAIL;
    }
    let queue_id = x_queue as usize;
    let item_size = unsafe {
        if (queue_id - 1) < QUEUE_ITEM_SIZE.len() {
            QUEUE_ITEM_SIZE[queue_id - 1]
        } else {
            IPC_PAYLOAD
        }
    };
    let mut msg = IpcMessage {
        src: 0,
        dst: queue_id,
        payload: [0; IPC_PAYLOAD],
        flags: 0,
    };
    // Copia apenas ux_item_size bytes (não IPC_PAYLOAD inteiro).
    let copy_len = item_size.min(IPC_PAYLOAD);
    unsafe {
        core::ptr::copy_nonoverlapping(
            pv_item_to_queue,
            msg.payload.as_mut_ptr() as *mut c_void,
            copy_len,
        );
    }
    let ret = unsafe {
        syscall(
            Syscall::IpcSend,
            queue_id,
            &msg as *const IpcMessage as usize,
            0,
        )
    };
    if ret == 0 {
        pdPASS
    } else {
        pdFAIL
    }
}

/// Recebe um item de uma fila. Mapeia para `SYS_IPC_RECV` da origem `x_queue`.
#[no_mangle]
pub extern "C" fn xQueueReceive(
    x_queue: QueueHandle_t,
    pv_buffer: *mut c_void,
    x_ticks_to_wait: TickType_t,
) -> BaseType_t {
    if x_queue.is_null() || pv_buffer.is_null() {
        return pdFAIL;
    }
    let queue_id = x_queue as usize;
    let item_size = unsafe {
        if (queue_id - 1) < QUEUE_ITEM_SIZE.len() {
            QUEUE_ITEM_SIZE[queue_id - 1]
        } else {
            IPC_PAYLOAD
        }
    };
    loop {
        let mut msg = IpcMessage {
            src: 0,
            dst: 0,
            payload: [0; IPC_PAYLOAD],
            flags: 0,
        };
        let ret = unsafe { syscall(Syscall::IpcRecv, queue_id, &mut msg as *mut IpcMessage as usize, 0) };
        if ret == 0 {
            let copy_len = item_size.min(IPC_PAYLOAD);
            unsafe {
                core::ptr::copy_nonoverlapping(msg.payload.as_ptr(), pv_buffer as *mut u8, copy_len);
            }
            return pdPASS;
        }
        if x_ticks_to_wait == 0 {
            return pdFAIL;
        }
        // Bloqueia: cede o processador e repete quando a tarefa for escalonada
        // novamente (ipc_send define Ready, despertando a tarefa).
        unsafe { syscall(Syscall::Yield, 0, 0, 0) };
    }
}

/// Toma um semáforo. Mapeia para `SYS_IPC_RECV` (fila binária) do descritor.
#[no_mangle]
pub extern "C" fn xSemaphoreTake(
    x_semaphore: SemaphoreHandle_t,
    x_ticks_to_wait: TickType_t,
) -> BaseType_t {
    if x_semaphore.is_null() {
        return pdFAIL;
    }
    loop {
        let mut msg = IpcMessage {
            src: 0,
            dst: 0,
            payload: [0; IPC_PAYLOAD],
            flags: 0,
        };
        let ret = unsafe {
            syscall(
                Syscall::IpcRecv,
                x_semaphore as usize,
                &mut msg as *mut IpcMessage as usize,
                0,
            )
        };
        if ret == 0 {
            return pdPASS;
        }
        if x_ticks_to_wait == 0 {
            return pdFAIL;
        }
        unsafe { syscall(Syscall::Yield, 0, 0, 0) };
    }
}

/// Libera um semáforo. Mapeia para `SYS_IPC_SEND` no descritor.
#[no_mangle]
pub extern "C" fn xSemaphoreGive(x_semaphore: SemaphoreHandle_t) -> BaseType_t {
    if x_semaphore.is_null() {
        return pdFAIL;
    }
    let msg = IpcMessage {
        src: 0,
        dst: x_semaphore as usize,
        payload: [0; IPC_PAYLOAD],
        flags: 0,
    };
    let ret = unsafe {
        syscall(
            Syscall::IpcSend,
            x_semaphore as usize,
            &msg as *const IpcMessage as usize,
            0,
        )
    };
    if ret == 0 {
        pdPASS
    } else {
        pdFAIL
    }
}
