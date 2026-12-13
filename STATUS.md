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
- **Correções nesta sessão (kernel):**
  - `save_current_sp`/`ipc_send`/`ipc_recv`/`task_sp`/`tick`: usavam `Option::map` + `unwrap` sobre cópia da tarefa, então escritas em `sp`, `ticks`, `ipc_*` e `state` eram perdidas. Agora usam `iter_mut().flatten().find(...)` para mutar a tarefa de verdade.
  - `add_task`: consumia o PID mesmo quando a tabela estava cheia e só alcançava 7 de 8 tarefas (`NEXT_PID` começava em 1). Agora checa o slot livre antes de reclamar o PID e usa `PID 1..=MAX_TASKS`.
  - `Spawn`: erro retornava `NoMem` (1), que colide com PID válido 1. Agora retorna `0` no erro (PID 0 nunca é atribuído).
  - `schedule_next`: era O(n²) com `find` aninhado; agora O(n).
- **Correções nesta sessão (arch-riscv):**
  - `trap.S` nunca era montado (sem `global_asm!`) → `trap_entry` indefinido no link. Agora integrado via `global_asm!(include_str!("trap.S"))`.
  - `trap.S` não avançava `mepc` após `ecall` → o `mret` reexecutava o `ecall` em loop. Agora avança `mepc` em 4 quando a causa é ecall de M-mode.
  - `_start` não copiava `.data` nem zerava `.bss` → estáticos (incluindo `TASKS`) nasciam com lixo (UB). Agora inicializa ambos via símbolos de `memory.x`.
  - `trap_handler`: encaminha argumentos da syscall, trata `cause 8` e `11`, preserva retorno no slot `a0` do frame do usuário.
- PMP de verdade e falha controlada em User Mode dependem de `configure_pmp`/`enter_user_mode` (stubs em `arch-riscv`) — hardware/QEMU necessário.

## Fase 3 — Camada FreeRTOS + Shell — IMPLEMENTADA (compilável; runtime depende de hardware)
- `freertos-shim`: 9 símbolos `#[no_mangle] extern "C"` traduzindo para syscalls via `ecall`. `xTaskCreate` → `SYS_SPAWN`, `vTaskDelay` → `SYS_SLEEP` funcionais; filas/semáforos mapeados para `SYS_IPC_SEND`/`SYS_IPC_RECV`.
- `hal-peripherals`: servidor de periféricos User Mode com protocolo IPC (`PeriphOp`: UartWrite/Read, GpioWrite/Read, SpiXfer, I2cXfer). Hardware é stub.
- `user-shell`: comandos `ps`, `free`, `ipc-stat`, `help` em buffer sem alocação.
- Apoios ao kernel: contador `IPC_SENT`, `ipc_stat_sent()`, `for_each_task()`.
- Critério de aceite requer `hal-peripherals` + UART real/QEMU — não executável aqui.

## Fase 4 — Servidor de Arquivos (VFS) e Servidor Gráfico LVGL — IMPLEMENTADA (compilável; runtime depende de hardware)
- `vfs-server`: protocolo IPC (`VfsOp`: Open/Read/Write/Stat/Readdir/Close), structs `VfsReq`/`VfsResp`/`VfsStat`/`VfsDirEntry`, `handle_ipc` + `vfs_*`. Operações de storage são stub (sem LittleFS/FAT32/PMP ainda).
- `lvgl-server`: protocolo IPC (`LvglOp`: DispFlush/IndevRead/LauncherDraw), structs `LvglReq`/`LvglResp`, `handle_ipc` + `lvgl_*`. LVGL e framebuffer físico são stubs (dependência externa não integrada).
- Critério de aceite ("Launcher LVGL renderizando na tela física e respondendo a toque/botões via IPC") requer LVGL + display físico/QEMU — não executável aqui.

## Próximos passos (ordem do spec)
1. `js-runtime-server` (Fase 5): motor JS + pontes Bruce Firmware / KryonOS.
2. `elf-loader` (Fase 6): carregador dinâmico de binários `.elf` (Tactility).

## Atalhos conhecidos (`shortcut:`)
- `freertos-shim`: `vTaskDelete` sem `SYS_Delete`; `xTaskGetTickCount` sem `SYS_GetTickCount`; `xQueueGenericCreate` sem registro de filas — adicionar quando o escalonador/precisar.
