# CLAUDE.md — CinderOS (microkernel Rust no_std para RISC-V)

Este documento é o guia de trabalho para sessões de Claude Code neste repositório. Condensa o estado atual do projeto e as regras de engenharia acordadas. Não substitui o README.md (usuário) nem o STATUS.md (controle de fases/débitos); complementa ambos com regras de operação da sessão.

---

## Missão e alvos

**CinderOS** — microkernel em Rust `#![no_std]` para `riscv32imac-unknown-none-elf` (QEMU virt hoje; ESP32-C3/C6 é roadmap, não suportado ainda). Isolamento de espaço de usuário via PMP (Physical Memory Protection), filas IPC estáticas (sem alocação dinâmica), syscalls via `ecall`, camada FreeRTOS (`freertos-shim`) e servidores de espaço de usuário (VFS, LVGL, HAL-peripherals, JS-runtime, ELF-loader, shell).

Alvo primário de build: `cargo build -p arch-riscv --release` (target `riscv32imac-unknown-none-elf`, runner QEMU via `.cargo/config.toml`).

---

## Regras inegociáveis (não redecidir)

Estas regras foram acordadas em sessões anteriores e devem ser respeitadas em toda mudança:

1. **Sem `unwrap`/`expect` em `kernel/` e servidores críticos.** Trate erros com `Result` e propagação explícita.
2. **Todo bloco `unsafe` com comentário `// SAFETY:`** justificando cada invariante (ponteiros válidos, aliamento, tempo de vida, exclusão de mutação simultânea, etc.).
3. **Sem alocação dinâmica no kernel.** Tudo é estático ou stack (`[T; N]`, `Option<Task>`, filas fixas de 64 bytes).
4. **Diffs mínimos, um patch por commit.** Nada de "enquanto estou aqui" ou refatoração fora do escopo do patch.
5. **Nunca commitar sobre CI vermelha.** Verificar com `scripts/check.sh` + `cargo build -p arch-riscv --release` + CI do GitHub Actions (inclui boot QEMU com banner e contador).
6. **Um commit lógico por patch.** Mensagem no estilo `Patch N: descrição curta`. Assinatura `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` nos commits gerados por sessão de IA.

---

## Decisões já tomadas (não redecidir)

Estas decisões estão implementadas e testadas. Não as questione em novas sessões sem motivo técnico sólido.

### Memória e PMP
- `_kernel_prot_end` (fim da área protegida, alinhado 4 KiB) é o símbolo de `valid_user_ptr`; no QEMU `_kernel_ram_end` = fim dos 64 MiB de RAM, mas a proteção usa `_kernel_prot_end`.
- Grain PMP = 4 KiB: o linker alinha bases **e** topos das seções `.user.*`; `encode_pmp` alinha base para baixo e topo para cima de forma defensiva.
- Região PMP 0 = `.user.text` + `.user.rodata` (RX).
- Símbolos de seção de usuário: `_suser_text` (início do `.user.text`), `_euser_text` (fim do `.user.text`), `_euser_rodata` (fim do `.user.rodata`).
- Região PMP de código das tarefas = `[_suser_text, _euser_text)` (RX), garantidamente não vazia e não invertida.
- Região PMP 2 = `t.bss` (subseção `.user.bss.<dono>`: `.user.bss.shared` padrão para tarefas genéricas, `.user.bss.vfs` para o servidor VFS, `.user.bss.lvgl` para o servidor LVGL). Alinhada a 4 KiB (grain PMP) via linker scripts `memory-qemu.x`/`memory.x`.

### IPC
- Nunca decodificar payload de IPC como enum `repr(u8)` (UB por discriminante inválido). Ler `op` como `u8` e campos por offset manual (`ptr::read_unaligned`).
- `IpcMessage` tem payload de 64 bytes (76 bytes no rv32 com header).
- Servidores sempre respondem (`Ok` + código de resultado no payload), nunca `Err` seco que faria o entry point descartar a resposta (`if let Ok` no loop de entrada).
- VFS: protocolo por índice de arquivo; `Read` devolve dados após o header `VfsResp`; `Write` recebe dados após o header `VfsReq`; cada `fd` tem dono (verificação de owner na leitura/escrita/fechamento).
- LVGL `DispFlush`: pixels inline no payload, nunca ponteiro do cliente (não desreferenciar ponteiro de espaço do cliente).

### Syscalls
| Número | Nome | Estado |
|--------|------|--------|
| 0 | `Yield` | Funcional |
| 1 | `Sleep` | Funcional |
| 2 | `Spawn` | Funcional (recebe `entry` em `a2`) |
| 3 | `IpcSend` | Funcional |
| 4 | `IpcRecv` | Funcional (retorna `NotReady` se fila vazia, não bloqueia) |
| 5 | `IpcCall` | Stub (NotReady) |
| 6 | `IrqBind` | Stub (NotReady) |
| 7 | `Invalid` | Reservado |
| 8 | `GetTickCount` | Funcional |
| 9 | `Delete` | Funcional |

### Build e CI
- `.cargo/config.toml`: `target = "riscv32imac-unknown-none-elf"`, `rustflags = ["-C", "link-arg=-Tmemory-qemu.x", "-C", "link-arg=--no-relax"]`, runner QEMU.
- `cargo check --target riscv32imac-unknown-none-elf` e `cargo build --release -p arch-riscv` devem passar antes de qualquer commit.
- CI do GitHub Actions (`.github/workflows/build.yml`): build, step `nm` (símbolos de servidor acima de `_ekernel_bss`), install QEMU, boot QEMU (banner + contador), diagnóstico de fault PCs, testes de host (`cargo test -p kernel`).

---

## Armadilhas conhecidas

- **LTO fat pode colocar código `core` monomorfizado de crate de servidor em `.kernel.text` e quebrar o step `nm` do CI** (ver commits `5c28411` e `2031af4`: a solução foi trocar indexação de array por aritmética de ponteiro no VFS, não apenas ajustar linker scripts).
- **Literais `b"..."` puros em código de U-mode vão para `.rodata.str1.1` e, sob LTO fat, podem cair em `.kernel.rodata` (fora das regiões PMP da tarefa).** O `link_section` do código não arrasta o dado: usar `static [u8; N]` com `#[link_section = ".user.rodata"]` explícito (mesmo padrão de `BANNER` em `main.rs`) para todo dado de U-mode lido em modo usuário.
- **`valid_own` só aceita buffer IPC na stack da própria tarefa** (não valida endereços de usuário arbitrários).
- **QEMU/clang não instaláveis localmente sem root/sudo** — passos de QEMU no CI rodam em `ubuntu-latest` com sudo; localmente só `cargo check`/`cargo build` são verificáveis.

---

## Estado atual (2026-12-14)

- **Fases 1-3**: funcionais (boot QEMU com banner `fase 6 (PMP + U-mode isolado) pronto` + contador preemptado pelo timer; IPC; FreeRTOS-shim compilável).
- **Fases 4-6**: stubs honestos (VFS, LVGL, JS-runtime, ELF-loader sem lib real; dependem de hardware/QEMU).
- **Patches 1-13 aplicados, CI verde em cada um** (ver STATUS.md).
- **Working tree limpo** em `origin/master`.

---

## Backlog em ordem (próximos patches)

1. **IPC bloqueante / `IpcCall` de verdade**.
2. **Syscalls de cópia validada**.
3. **Camada de placa ESP32-C3/C6 + imagem bootável**.

---

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
