# CinderOS — Microkernel Rust no_std para RISC-V (ESP32-C3/C6 / QEMU virt)

Microkernel escrito em Rust [`#![no_std]`], com isolamento de espaço de usuário via **PMP** (Physical Memory Protection) no RISC-V, escalonador por varredura limitada por `MAX_TASKS=16`, filas IPC estáticas (sem alocação dinâmica) e suporte a múltiplas arquiteturas via trait `Arch`.

**Alvo primário:** `riscv32imac-unknown-none-elf` (QEMU virt, ESP32-C3/C6)  
**Toolchain:** `cargo 1.93.1`, target `riscv32imac-unknown-none-elf`  
**Licença:** MIT OR Apache-2.0

---

## Estrutura do workspace

| Crate | Responsabilidade |
|-------|------------------|
| `crates/kernel` | Núcleo agnóstico: `trait Arch`, escalonador por varredura limitada (`MAX_TASKS=16`, `IPC_Q=4`), dispatcher de syscalls, estado das tarefas |
| `crates/arch-riscv` | Implementação RISC-V: `trap.S`, `_start`, `trap_handler`, PMP, timer CLINT, troca de contexto via `mret` |
| `crates/arch-arm` | Implementação ARM (estrutura paralela) |
| `crates/syscall-abi` | ABI compartilhada: enum `Syscall`, struct `IpcMessage` (payload de 64 bytes, 76 bytes no rv32), `KernelError`, `KernelResult` |
| `crates/freertos-shim` | 9 símbolos `#[no_mangle]` traduzindo chamadas FreeRTOS para syscalls via `ecall` |
| `crates/servers/hal-peripherals` | Servidor de periféricos User Mode (UART, GPIO, SPI, I2c via IPC) |
| `crates/servers/net-server` | Servidor de rede (stub vazio; sem implementação ainda) |
| `crates/servers/vfs-server` | Servidor de sistema de arquivos (Open/Read/Write/Stat/Readdir/Close via IPC) |
| `crates/servers/lvgl-server` | Servidor gráfico (DispFlush/IndevRead/LauncherDraw via IPC) |
| `crates/servers/js-runtime-server` | Runtime JS (Eval/Require/Call/GarbageCollect via IPC) |
| `crates/servers/elf-loader` | Carregador dinâmico ELF32 para apps nativos |
| `crates/user-shell` | Shell simples (`ps`, `free`, `ipc-stat`, `help`) sem alocação |

---

## Build

```bash
# Adicionar target RISC-V (uma única vez)
rustup target add riscv32imac-unknown-none-elf

# Build do kernel (RISC-V)
cargo build -p arch-riscv --release

# Build para host (testes de kernel)
cargo test -p kernel --tests --target x86_64-unknown-linux-gnu

# Alias para rodar no QEMU (exige qemu-system-riscv32)
cargo qemu
```

O `.cargo/config.toml` já está configurado com:
- `target = "riscv32imac-unknown-none-elf"`
- `rustflags = ["-C", "link-arg=-Tmemory-qemu.x", "-C", "link-arg=--no-relax"]`
- `runner = "qemu-system-riscv32 -machine virt -bios none -nographic -kernel"`

---

## Execução no QEMU

```bash
# Instalar QEMU (Ubuntu/Debian)
sudo apt-get install -y qemu-system-riscv qemu-system-misc

# Rodar o kernel
cargo qemu
```

Saída esperada na UART (serial):
```
rust-microkernel-os: fase 6 (PMP + U-mode isolado) pronto
0
1
2
3
...
```

O contador é impresso pela tarefa `init_task` em U-mode, preemptado pelo timer a cada `TICK_MS` (10 ms).

---

## Mapa de memória (QEMU virt)

Definido em `memory-qemu.x`. RAM em `0x8000_0000` (64M):

```
0x8000_0000  .kernel.text   Código privilegiado (M-mode)
             .kernel.rodata
             .kernel.data
             .kernel.bss    TASKS, FRAMES, NEXT_MEPC, etc.
             .kernel.stack  Pilha dedicada do kernel (16K)
             .user.text     Código de tarefas (U-mode) — símbolo _suser_text
                                _euser_text = fim do .user.text
             .user.rodata   Dados só-leitura de tarefas
                             _euser_rodata = fim do .user.rodata
             .user.bss      Dados não inicializados de tarefas
             .user.stacks   Pilhas de tarefas (4 KB cada)
0x8400_0000  _kernel_ram_end = 0x8000_0000 + 64M
```

**PMP:** Região de código das tarefas = `[_suser_text, _euser_rodata)` (RX).
Região de dados de usuário = seções `.user.bss`, `.user.stacks` (após `_suser_text`).
`_kernel_prot_end` delimita a área protegida do kernel para `valid_own`.
UART NS16550 em `0x1000_0000` (janela RW inicial).

---

## Syscalls (via `ecall`)

| Número | Nome | Descrição |
|--------|------|-----------|
| 0 | `Yield` | Cedula voluntária do processador |
| 1 | `Sleep` | Dorme por N ticks |
| 2 | `Spawn` | Cria nova tarefa |
| 3 | `IpcSend` | Envia mensagem IPC (payload de 64 bytes) |
| 4 | `IpcRecv` | Recebe mensagem IPC |
| 5 | `IpcCall` | Síncrono: send + recv (stub, NotReady) |
| 6 | `IrqBind` | Associa IRQ a handler (stub, NotReady) |
| 7 | `Invalid` | Reservado |
| 8 | `GetTickCount` | Retorna tick global |
| 9 | `Delete` | Remove tarefa |

---

## CI (GitHub Actions)

Workflow `.github/workflows/build.yml`, rodado em todo `push` e `pull_request`:

1. **Build**: `cargo build -p arch-riscv --release` para `riscv32imac-unknown-none-elf`
2. **Símbolos (nm)**: Verifica que símbolos de tarefas estão acima de `_ekernel_bss` (região de usuário válida)
3. **QEMU boot**: Instala `qemu-system-riscv32`, carrega o ELF, captura `boot.log`, verifica banner e contador
4. **Diagnóstico de faults**: Extrai `_suser_start`, `_euser_text`, entradas de tarefa e `FAULTPCS` do `boot.log`
5. **Testes de host**: `cargo test -p kernel` para `x86_64-unknown-linux-gnu`

---

## Resultados de boot (provas)

O boot real é validado a cada `push`/`pull_request` no GitHub Actions (`.github/workflows/build.yml`), executando QEMU `qemu-system-riscv32 -machine virt` no `ubuntu-latest`:

- **Banner:** `rust-microkernel-os: fase 6 (PMP + U-mode isolado) pronto` é capturado na saída serial (UART) — confirma que `_start`, o banner UART e a inicialização básica funcionam.
- **Contador:** A tarefa `init_task` imprime `0, 1, 2, ...` em U-mode, preemptada pelo timer CLINT a cada `TICK_MS` (10 ms) — prova de escalonamento preemptivo e de troca de contexto via `mret`.
- **Sem faults de U-mode:** Nenhuma linha `F<pc> <sp> [IO][UM]` aparece no `boot.log` durante o boot — confirma isolamento de PMP e que nenhuma tarefa morre no boot.
- **Prazo:** O QEMU é limitado a 20s (`timeout 20`); o kernel roda em loop infinito, então código de saída diferente de zero (ou timeout 124) é esperado e aceito.

Para reproduzir localmente:

```bash
cargo build -p arch-riscv --release
timeout 20 qemu-system-riscv32 \
  -machine virt -bios none -nographic -display none -monitor none \
  -serial file:boot.log \
  -kernel target/riscv32imac-unknown-none-elf/release/arch-riscv
```

> `qemu-system-riscv32` não está instalável neste ambiente de desenvolvimento sem root/sudo, portanto o boot real só é verificável no GitHub Actions.

---

## Status do desenvolvimento

Consulte [`STATUS.md`](STATUS.md) para o controle detalhado de fases, débitos técnicos e critérios de aceite.

Resumo das fases:
- **Fase 1** — Fundação Bare-Metal, trait Arch e Boot — CONCLUÍDA
- **Fase 2** — Isolamento PMP, Syscalls e IPC — IMPLEMENTADA (U-mode ativo; boot depende de QEMU)
- **Fase 3** — Camada FreeRTOS + Shell — IMPLEMENTADA (compilável)
- **Fase 4** — Servidor de Arquivos (VFS) e Servidor Gráfico LVGL — IMPLEMENTADA (compilável)
- **Fase 5** — Suporte às Lojas JS (Bruce Firmware & KryonOS) — IMPLEMENTADA (compilável)
- **Fase 6** — Carregador Dinâmico ELF — IMPLEMENTADA (compilável)

---

## Contribuindo

1. Faça um fork do repositório
2. Crie uma branch para sua feature (`git checkout -b feature/minha-feature`)
3. Commit suas mudanças (`git commit -m "feat: descrição"`)
4. Push para a branch (`git push origin feature/minha-feature`)
5. Abra um Pull Request

---

## Licença

Dual-licensed sob MIT OR Apache-2.0.
