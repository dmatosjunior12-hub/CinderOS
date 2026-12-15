# Testes de Boot Real — GitHub Actions e GitHub Codespaces

Informações de referência sobre como rodar o boot real do CinderOS em QEMU na nuvem, sem depender de hardware local.

## Contexto

O CinderOS é um microkernel Rust `#![no_std]` para `riscv32imac-unknown-none-elf` (QEMU virt hoje; ESP32-C3/C6 é roadmap). Localmente, sem QEMU/clang instaláveis sem root/sudo, só `cargo check`/`cargo build` são verificáveis. O boot real em QEMU depende de CI na nuvem.

## 1. GitHub Actions (Automação de Boot a cada Push)

É gratuito para repositórios públicos e possui limite generoso para privados. Configurar um arquivo `.github/workflows/test.yml` que:

1. Baixa o toolchain Rust
2. Adiciona o target `riscv32imac-unknown-none-elf`
3. Instala `qemu-system-riscv32` (ou o fork da Espressif)
4. Compila o binário (`cargo build -p arch-riscv --release`)
5. Roda o QEMU em modo headless com limite de tempo
6. Valida a saída da porta serial (UART)

### Como verificar o boot real

Rodar QEMU em modo headless (`-nographic`) com um limite de tempo (`timeout 10s`) e verificar se a string esperada do kernel aparece no log (ex: banner do CinderOS).

### Vantagem

Garante que nenhuma alteração futura quebre o processo de inicialização.

## 2. GitHub Codespaces (Ambiente Completo no Navegador)

Oferece uma máquina virtual Ubuntu completa acessível direto pelo navegador (com VS Code integrado), com 60 horas gratuitas por mês na conta pessoal.

### Como funciona

1. Abrir o repositório no GitHub Codespaces
2. Instalar o toolchain Rust e o QEMU no terminal integrado (ou automatizar via `.devcontainer/devcontainer.json`)
3. Executar o QEMU manualmente para depurar registradores, memória e saída serial em tempo real
4. Conectar GDB ao QEMU para debug interativo

### Vantagem

Ideal para debug interativo com GDB conectado ao QEMU sem depender do hardware local.

## Status

Documentação de referência salva para continuação futura. Ainda não implementado no repositório.
