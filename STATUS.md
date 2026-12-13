# STATUS — CinderOS (rust-microkernel-os)

Estado do repositório em 2026-12-13. Alvo primário: `riscv32imac-unknown-none-elf` (ESP32-C3/C6 / QEMU virt).
Toolchain: `cargo 1.93.1`, target `riscv32imac-unknown-none-elf` instalado. `cargo check` passa.
**QEMU não está instalado neste ambiente** — boot real em QEMU/placa não é verificável aqui; validação é por `cargo check`.

## Fase 1 — Fundação Bare-Metal, trait Arch e Boot — CONCLUÍDA
- Cargo Workspace (`crates/`), `.cargo/config.toml` (target riscv32, `memory.x`, runner QEMU), `memory.x` com FLASH/RAM_KERNEL/RAM_IPC_SHM/RAM_USER.
- `kernel/src/lib.rs`: `trait Arch`, Task/scheduler O(1), filas IPC estáticas (`MAX_TASKS=8`, `IPC_Q=4`), `syscall_handler`.
- `arch-riscv/src/trap.S`: salva/restaura 30 GPRs, despacha `ecall`/timer para `trap_handler` (Rust).
- `arch-riscv/src/main.rs`: `_start`, banner UART, panic handler.
- Critério de aceite (banner + 2 tarefas via timer) depende de QEMU/placa — não executável aqui.

## Fase 2 — Isolamento PMP, Syscalls e IPC — CONCLUÍDA (parcialmente)
- `syscall-abi`: `Syscall` (Yield/Sleep/Spawn/IpcSend/IpcRecv/IpcCall/IrqBind), `IpcMessage` (64 bytes), `KernelError`, `KernelResult`.
- `SYS_Yield`, `SYS_Sleep`, `SYS_Spawn` funcionais.
- **Correções nesta sessão:** `SYS_IpcSend`/`SYS_IpcRecv` saíam `NotReady` (stub) — agora leem/escrevem a mensagem no ponteiro de usuário. `trap_handler` não encaminhava os argumentos da syscall (`syscall_handler(s,0,0,0)`) e só tratava `cause == 8`, mas `ecall` em M-mode gera `cause == 11` (o `context_switch` usa `ecall`); agora encaminha argumentos, trata cause 8 e 11, e preserva o retorno da syscall no slot `a0` do frame do usuário (antes era perdido pela recarga de `LOAD_GPREGS`).
- PMP de verdade e falha controlada em User Mode dependem de `configure_pmp`/`enter_user_mode` (stubs em `arch-riscv`) — hardware/QEMU necessário.

## Fase 3 — Camada FreeRTOS + Shell — EM ANDAMENTO
- `freertos-shim`: implementada com os 9 símbolos `#[no_mangle] extern "C"` (`xTaskCreate`, `vTaskDelete`, `vTaskDelay`, `xTaskGetTickCount`, `xQueueGenericCreate`, `xQueueGenericSend`, `xQueueReceive`, `xSemaphoreTake`, `xSemaphoreGive`) traduzindo para syscalls via `ecall`. `xTaskCreate` → `SYS_SPAWN`, `vTaskDelay` → `SYS_SLEEP` funcionais; filas/semáforos mapeados para `SYS_IPC_SEND`/`SYS_IPC_RECV`.
- Pendente: `hal-peripherals` (driver UART/GPIO/SPI/I2C em User Mode com PMP), `user-shell` (`ps`, `free`, `ipc-stat` sobre UART).
- Critério de aceite ("programa com API C do FreeRTOS roda em User Mode e responde no shell serial") requer `hal-peripherals` + UART real/QEMU — não executável aqui.

## Próximos passos (ordem do spec)
1. `hal-peripherals` + `user-shell` (Fase 3) — dependem de UART/PMP.
2. `vfs-server` + `lvgl-server` (Fase 4).
3. `js-runtime-server` (Fase 5), `elf-loader` (Fase 6).

## Atalhos conhecidos (`shortcut:`)
- `freertos-shim`: `vTaskDelete` sem `SYS_Delete`; `xTaskGetTickCount` sem `SYS_GetTickCount`; `xQueueGenericCreate` sem registro de filas — adicionar quando o escalonador/precisar.
