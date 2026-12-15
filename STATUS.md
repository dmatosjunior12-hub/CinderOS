# STATUS — CinderOS (rust-microkernel-os)

Estado do repositório em 2026-12-14. Alvo primário: `riscv32imac-unknown-none-elf` (ESP32-C3/C6 / QEMU virt).
Toolchain: `cargo 1.93.1`, target `riscv32imac-unknown-none-elf` instalado. `cargo check` passa.
**QEMU não está instalado neste ambiente** — boot real em QEMU/placa não é verificável aqui; validação é por `cargo check`.

## Fase 1 — Fundação Bare-Metal, trait Arch e Boot — CONCLUÍDA
- Cargo Workspace (`crates/`), `.cargo/config.toml` (target riscv32, `memory.x`, runner QEMU), `memory.x` com FLASH/RAM_KERNEL/RAM_IPC_SHM/RAM_USER.
- `kernel/src/lib.rs`: `trait Arch`, Task/scheduler, filas IPC estáticas (`MAX_TASKS=16`, `IPC_Q=4`), `syscall_handler`.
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

O que está implementado: kernel com scheduler por varredura limitada, filas IPC estáticas, syscalls (Yield/Sleep/Spawn/IpcSend/IpcRecv/IpcCall/IrqBind/GetTickCount/Delete — IpcCall e IrqBind são stubs NotReady), task stack 4 KB, PMP com janela UART-only (CLINT negado), syscalls 8 e 9 mapeadas, stacks rodando em U-mode, `hal-peripherals` como tarefa de boot, `--no-relax` nos rustflags, `cargo check` passando para `riscv32imac-unknown-none-elf`.

### Patches aplicados (sessão 2026-12-14)

Patches 1-8 aplicados, commitados e pushados para `origin/master`, com CI verde em cada um (incluindo boot QEMU com banner `fase 6 (PMP + U-mode isolado) pronto` e contador preemptado pelo timer):

- **Patch 1**: boot QEMU — PMP cobre `.user.rodata`, grain 4 KiB, `_kernel_prot_end`, validações Spawn/Delete
- **Patch 2**: trap_handler — só MTIP avança tick, MPP==3 para, idle imortal
- **Patch 3**: servidores — nunca decodificar payload como enum (evita UB discriminante)
- **Patch 4**: vfs-server `handle_ipc` rewrite (owner checks, dados inline) + micro-fix: eliminação de `core::slice::index_mut` via aritmética de ponteiro (corre step `nm` do CI sob LTO fat), `#[allow(dead_code)]` em `find_file`
- **Patch 5**: lvgl-server — `lvgl_disp_flush_cb` virou `pub unsafe fn` + doc `# Safety`; `arg0` → `_arg0`, removido `let _ = arg0;`
- **Patch 6**: hal-peripherals — `handle_ipc` retorna `Ok` com `PeriphResult::NotReady` no payload (não descarta resposta)
- **Patch 7**: freertos-shim — `#[link_section = ".user.text"]` em 9 funções + `.user.bss` em `QUEUE_ITEM_SIZE`
- **Patch 8**: timer — leitura consistente hi/lo/hi do mtime com retry; constante nomeada `MTIME_HZ = 10_000_000`

- **Patch 9**: documentação (README.md, CLAUDE.md, STATUS.md).
- **Patch 9.1**: errata — `valid_user_ptr` corrigido em CLAUDE.md, PMP e stubs IpcCall/IrqBind documentados no README, "varredura limitada" descrita, endereços absolutos removidos.
- **Patch 10**: gates `#[cfg(target_arch = "riscv32")]` em `arch-riscv` (lib, main, servidores) + teste `encode_alinha_grain_4k` + CI (`cargo test -p arch-riscv --lib`).
- **Patch 10.1**: completa gates de host — `freertos-shim` syscall helper, `main.rs` `#![cfg(target_arch = "riscv32")]`, API parity de `RiscvArch`, CLAUDE.md `valid_user_ptr`, CI `cargo check --workspace` no host.
- **Patch 10.2**: remove `required-features` do `[[bin]]` do `arch-riscv` (eliminava build silencioso sem ELF); `#![cfg]` de `main.rs` vira gates por-item com `panic_handler` stub de host; CI volta a `cargo build -p arch-riscv --release`.

- **Patch 11a**: CI desassembla o PC do fault no binário do CI — step "dono dos PCs de fault (diag)" em build.yml agora roda llvm-objdump em volta de cada PC extraído de boot.log, imprimindo ::error::FAULT-PC com dono (símbolo + offset) e instruções adjacentes. Step é defensivo (exit 0, if: always) para nunca reprovar um job que passou no boot.

- **Patch 11b**: limpeza de código morto — removido Task.sp/entry/restarts, NEXT_SP, set_next_sp/next_sp, task_sp(), static mut IPC_SENT, [workspace.dependencies] inutilizado; comentários esclarecedores em net-server e arch-arm.

- **Patch 12**: correção do fault de boot no vfs-server — substituiu 4 literais `b"..."` em `ramfs_init()` por `static [u8; N]` com `#[link_section = ".user.rodata"]` (mesmo padrão de `BANNER` em `main.rs`), evitando que dados de U-mode caiam em `.kernel.rodata` (fora das regiões PMP da tarefa) sob LTO fat. Step de boot no CI agora reprova qualquer linha `F<pc> <sp> [IO][UM]` no `boot.log`.

- **Patch 13**: `.user.bss` por tarefa — regiao PMP 2 (`t.bss`) deixa de ser o `.user.bss` inteiro (compartilhado por todas as tarefas) e passa a apontar para uma subsecao nomeada: `.user.bss.shared` (padrao de add_task), `.user.bss.vfs` (somente servidor VFS) ou `.user.bss.lvgl` (somente servidor LVGL). Linker scripts `memory-qemu.x` e `memory.x` dividem `.user.bss` em 3 subsecoes alinhadas a 4 KiB com simbolos `_suser_bss_*`/`_euser_bss_*`. `Task` ganha campo `bss: Region`; novo `set_bss()` espelha `set_mmio()`. Mantido o total de 4 slots PMP (sem expandir `encode_pmp`). Removido campo `Task.sp` (morto desde Patch 11b).

### Armadilha conhecida — step `nm` do CI

O LTO fat pode colocar código `core` monomorfizado de crate de servidor em `.kernel.text` (abaixo de `_ekernel_bss`) e quebrar o step `nm` do CI. A solução foi trocar indexação de array por aritmética de ponteiro (`as_ptr().add` / `as_mut_ptr().add`) no VFS, não apenas ajustar linker scripts (ver commits `5c28411` e `2031af4`).

### Débitos restantes (backlog em ordem)

1. ~~Limpeza de código morto~~ (feito no Patch 11b).
2. ~~`.user.bss` por tarefa~~ (feito no Patch 13).
3. IPC bloqueante / `IpcCall` de verdade.
4. Syscalls de cópia validada.
5. Camada de placa ESP32-C3/C6 + imagem bootável.

### Itens já resolvidos (não são mais débitos)

- `valid_ptr` existe e usa `_kernel_prot_end` (não `_kernel_ram_end`) para validação.
- `kill_current` funciona via Zombie + `Delete`.
- `MAX_TASKS=16` já está em vigor (não mais 8).
- `IpcSend` carimba `msg.src` com `current_pid`.
- **.user.bss por tarefa**: corrigido no Patch 13 — `.user.bss` dividido em 3 subsecoes (`.user.bss.shared`, `.user.bss.vfs`, `.user.bss.lvgl`) alinhadas a 4 KiB; regiao PMP 2 de cada tarefa (`t.bss`) aponta apenas para a subsecao do proprio dono. Linker scripts `memory-qemu.x`/`memory.x` atualizados; `Task.bss` + `set_bss()` no kernel.
- **Fault de boot no vfs-server**: corrigido no Patch 12 — literais `b"..."` em `ramfs_init()` substituídos por `static [u8; N]` com `#[link_section = ".user.rodata"]` (fora de `.kernel.rodata`, dentro da região PMP RX da tarefa). CI agora rejeita qualquer linha `F<pc> <sp> [IO][UM]` no `boot.log`.
