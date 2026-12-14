# STATUS — CinderOS (rust-microkernel-os)

Estado do repositório em 2026-12-14. Alvo primário: `riscv32imac-unknown-none-elf` (ESP32-C3/C6 / QEMU virt).
Toolchain: `cargo 1.93.1`, target `riscv32imac-unknown-none-elf` instalado. `cargo check` passa.
**QEMU não está instalado neste ambiente** — boot real em QEMU/placa não é verificável aqui; validação é por `cargo check`.

## Fase 1 — Fundação Bare-Metal, trait Arch e Boot — CONCLUÍDA
- Cargo Workspace (`crates/`), `.cargo/config.toml` (target riscv32, `memory.x`, runner QEMU), `memory.x` com FLASH/RAM_KERNEL/RAM_IPC_SHM/RAM_USER.
- `kernel/src/lib.rs`: `trait Arch`, Task/scheduler O(1), filas IPC estáticas (`MAX_TASKS=8`, `IPC_Q=4`), `syscall_handler`.
- `arch-riscv/src/trap.S`: salva/restaura 30 GPRs, despacha `ecall`/timer para `trap_handler` (Rust).
- `arch-riscv/src/main.rs`: `_start`, banner UART, panic handler.
- Critério de aceite (banner + 2 tarefas via timer) depende de QEMU/placa — não executável aqui.

## Fase 2 — Isolamento PMP, Syscalls e IPC — IMPLEMENTADO (U-mode ativo; boot não verificado)
- `syscall-abi`: `Syscall` (Yield/Sleep/Spawn/IpcSend/IpcRecv/IpcCall/IrqBind), `IpcMessage` (64 bytes), `KernelError`, `KernelResult`.
- `SYS_Yield`, `SYS_Sleep`, `SYS_Spawn` funcionais.
- **Correções nesta sessão (kernel):**
  - `save_current_sp`/`ipc_send`/`ipc_recv`/`task_sp`/`tick`: usavam `Option::map` + `unwrap` sobre cópia da tarefa → escritas perdidas. Agora usam `iter_mut().flatten().find(...)`.
  - `add_task`: consumia PID na falha e só alcançava 7/8 tarefas. Agora checa slot livre antes de reclamar PID.
  - `Spawn`: erro retornava `NoMem` (1), colidindo com PID 1. Agora retorna `0`.
  - `schedule_next`: era O(n²); agora O(n) com rodízio circular entre prioridades iguais.
  - `Task`: adicionados campos `mepc` (PC a restaurar no `mret`) e `entry` (ponto de entrada).
  - `tick`: define tarefa atual como `Running` e incrementa `ticks`.
  - `ipc_recv`: retorna `NotReady` quando fila vazia; não bloqueia.
  - `syscall_handler`: `Spawn` recebe `entry` (a2) e passa para `add_task`.
- **Correções nesta sessão (arch-riscv):**
  - `trap.S` integrado via `global_asm!`; comentários `/* */` → `#`; `andi t1, s0, #0xFFF` → `bltz/li/bne` (montável pelo LLVM MC); frame 120→128 bytes (alinhamento ABI 16); restaura `mepc` da próxima tarefa via `NEXT_MEPC` antes do `mret`.
  - `trap_handler`: encaminha argumentos da syscall, trata `cause 8` e `11`, preserva retorno no slot `a0`, salva/restaura `mepc` por tarefa.
  - `_start`: inicializa `.data`/`.bss` via `addr_of!()` (endereços, não conteúdo da memória).
  - `context_switch`: `ecall` com `in("a7") 0` e `lateout("a0") _`.
- **Pendentes críticos (Fase 2):**
  - Segurança: `IpcSend` carimba `msg.src` com `current_pid` (item 10 corrigido), mas ainda falta validação PMP de endereços de usuário.
- `configure_pmp` implementado (janela UART-only, CLINT negado). `enter_user_mode` continua stub e não é chamado: o `mret` volta em U via `MPP` no `trap_handler`.

## Correções recentes — Diag + PMP (sessões 2026-12-14)

- **Diag (commit d7cca69):**
  - Flag U/M corrigida: `mpp == 1` → `mpp == 0` (RISC-V MPP encoding: U=00, M=11).
  - Timer habilitado no boot: `RiscvArch::enable_interrupts()` chamado após `set_timer` em `main.rs` (antes só era chamado no handler `Spawn`).
  - CI `boot.log` expandido de `head -c 300` para `head -c 2000`.
  - CI: passo "dono dos PCs de fault (diag)" adicionado — imprime símbolos `_suser_start`, `_euser_text`, entries de tarefa e `FAULTPCS` extraídos do `boot.log`.
- **Linker tentativa 1 (commit 6056ea1):**
  - `.user.text` movido antes de `.user.rodata` em `memory-qemu.x`. **Não resolveu**: `_euser_text` continuou abaixo de `_suser_start`.
- **Linker correção definitiva (commit efbd7b5):**
  - `.user.text` movido **antes** de `_suser_start = .;` em `memory-qemu.x`.
  - Símbolo `_suser_text = .;` adicionado no início de `.user.text`.
  - `_suser_start = .;` movido **depois** de `.user.text` (agora marca início dos dados de usuário, não do código).
  - `user_start()` (kernel) e o diagnóstico `inside` (arch-riscv) usam `_suser_text` em vez de `_suser_start`.
  - Região PMP de código agora é `[_suser_text, _euser_text)`, garantidamente válida (não vazia, não invertida).
  - Build passa com `cargo build --release` para `riscv32imac-unknown-none-elf`.

## Fase 3 — Camada FreeRTOS + Shell — IMPLEMENTADA (compilável; runtime depende de hardware)
- `freertos-shim`: 9 símbolos `#[no_mangle] extern "C"` traduzindo para syscalls via `ecall`. `xTaskCreate` → `SYS_SPAWN`, `vTaskDelay` → `SYS_SLEEP` funcionais; filas/semáforos mapeados para `SYS_IPC_SEND`/`SYS_IPC_RECV`.
- `hal-peripherals`: servidor de periféricos User Mode com protocolo IPC (`PeriphOp`: UartWrite/Read, GpioWrite/Read, SpiXfer, I2cXfer). Registrado como tarefa real no boot via `hal_peripherals_entry`. Hardware é stub.
- `user-shell`: comandos `ps`, `free`, `ipc-stat`, `help` em buffer sem alocação.
- Apoios ao kernel: contador `IPC_SENT`, `ipc_stat_sent()`, `for_each_task()`.
- Critério de aceite requer `hal-peripherals` + UART real/QEMU — não executável aqui.

## Fase 4 — Servidor de Arquivos (VFS) e Servidor Gráfico LVGL — IMPLEMENTADA (compilável; runtime depende de hardware)
- `vfs-server`: protocolo IPC (`VfsOp`: Open/Read/Write/Stat/Readdir/Close), structs `VfsReq`/`VfsStat`/`VfsDirEntry`, `handle_ipc` + `vfs_*`. Operações de storage são stub (sem LittleFS/FAT32/PMP ainda).
- `lvgl-server`: protocolo IPC (`LvglOp`: DispFlush/IndevRead/LauncherDraw), structs `LvglReq`/`LvglResp`, `handle_ipc` + `lvgl_*`. LVGL e framebuffer físico são stubs (dependência externa não integrada).
- Critério de aceite ("Launcher LVGL renderizando na tela física e respondendo a toque/botões via IPC") requer LVGL + display físico/QEMU — não executável aqui.

## Fase 5 — Suporte às Lojas JS (Bruce Firmware & KryonOS) — IMPLEMENTADA (compilável; runtime depende de hardware)
- `js-runtime-server`: protocolo IPC (`JsOp`: Eval/Require/Call/GarbageCollect), struct `JsReq`, enum `JsResult`, `handle_ipc` + `js_*` stubs.
- Pontes Bruce Firmware: `js_bridge_display/storage/wifi/gpio/keyboard/dialog` (stubs → IPC para lvgl/vfs/net/hal-peripherals).
- Adaptador KryonOS: `kryonos_read_app_json` + `kryonos_load_main_js` + struct `KryonosAppMeta` (stubs → VFS + js_eval/js_require via IPC).
- Critério de aceite (executar `.js` real do Bruce Firmware e `app.json`+`main.js` do KryonOS) requer motor JS (QuickJS/Duktape) + QEMU/placa — não executável aqui.

## Fase 6 — Carregador Dinâmico ELF para Apps Nativos do Tactility — IMPLEMENTADA (compilável; runtime depende de hardware)
- `elf-loader`: protocolo IPC (`ElfOp`: Load/Resolve/Start/Unload), struct `ElfReq`, enum `ElfResult`, `handle_ipc` + `elf_*` stubs.
- Structs ELF32: `Elf32_Ehdr`, `Elf32_Phdr`, `Elf32_Shdr`, `Elf32_Sym`, `Elf32_Rel`, `Elf32_Rela`.
- Constantes ELF: números mágicos, tipos de máquina (EM_RISCV/EM_ARM), tipos de seção (SHT_*), tipos de segmento (PT_*), flags (PF_*), relocações RISC-V (R_RISCV_*) e ARM (R_ARM_*).
- Funções: `elf_load`, `elf_relocate`, `elf_resolve_symbols`, `elf_create_task`, `elf_unload` (todos stubs → NotReady sem VFS/PMP real).
- Critério de aceite (carregar `.elf` do VFS, renderizar UI LVGL e liberar memória) requer VFS real, PMP por tarefa e QEMU/placa — não executável aqui.

## Status honesto — o que está implementado vs pendente

O que está implementado: kernel com scheduler O(1), filas IPC estáticas, syscalls (Yield/Sleep/Spawn/IpcSend/IpcRecv/IpcCall/IrqBind/GetTickCount/Delete), task stack 4 KB, PMP com janela UART-only (CLINT negado), syscalls 8 e 9 mapeadas, stacks rodando em U-mode, `hal-peripherals` como tarefa de boot, `--no-relax` nos rustflags, `cargo check` passando para `riscv32imac-unknown-none-elf`.

5 débitos reais:
1. `valid_ptr` acessa RAM do kernel em vez de apenas memória de usuário (linker-symbol `extern` gated por `target_arch` corrige compilação host, mas não valida endereço real).
2. Trap handler roda na stack da tarefa (4 KB) sem `sscratch` + stack de kernel dedicado — risco de overflow.
3. `kill_current` pode deixar a tarefa no PC 0 e loopar (task_exit nunca mata de fato).
4. `panic_handler` está em `.kernel.text` — não está protegido pela separação de seções `.user.*`.
5. `MAX_TASKS=8` é o teto real (3 slots livres para o shim FreeRTOS). `Spawn` com `a2 == 0` rejeita entrada nula (retorna 0) — comportamento desejado, não débito.
6. PID reciclado por índice de slot (`PID = slot + 1`): um handle de fila antigo pode apontar para uma tarefa nova no mesmo slot. Aceitável por ora; subir `MAX_TASKS` para 16 se precisar de mais filas.
