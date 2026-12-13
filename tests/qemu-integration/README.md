# Testes de integração QEMU (Fase 1–2)

Pasta excluída do workspace Cargo (`exclude = ["tests/qemu-integration"]`).
Aqui vão os testes automatizados de boot, preempção, IPC e isolamento PMP
no QEMU RISC-V `virt`, conforme o `PROMPT_MICROKERNEL_RUST_LVGL.md`.

## Pré-requisito

- `qemu-system-riscv32` instalado no host.
- Toolchain `riscv32imac-unknown-none-elf` (`rustup target add riscv32imac-unknown-none-elf`).

## Como rodar

```bash
# na raiz do workspace
cargo build --target riscv32imac-unknown-none-elf
qemu-system-riscv32 -machine virt -kernel target/riscv32imac-unknown-none-elf/debug/kernel
```

> shortcut: QEMU não está instalado neste ambiente de desenvolvimento, então estes
> testes não são executáveis aqui; validar o boot real requer o `qemu-system-riscv32`
> ou uma placa ESP32-C6/C3 física.
