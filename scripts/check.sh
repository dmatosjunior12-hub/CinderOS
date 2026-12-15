#!/usr/bin/env bash
# Verificacoes que o `cargo check` nao faz. Requer clang e rustc (host).
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== 1/2 trap.S monta para rv32imac =="
clang --target=riscv32 -march=rv32imac -x assembler -c crates/arch-riscv/src/trap.S -o /dev/null

echo "== 2/2 testes do kernel e arch-riscv no host =="
HOST="$(rustc -vV | sed -n 's/^host: //p')"
cargo check --workspace --target "$HOST"
cargo test -p kernel --tests --target "$HOST" -- --test-threads=1
cargo test -p arch-riscv --lib --target "$HOST" -- --test-threads=1
echo "OK"
