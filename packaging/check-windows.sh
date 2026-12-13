#!/bin/bash
# Type-check the Windows build from another system. It compiles nothing that runs, but every
# line of Windows-only code goes through the compiler.
# Needs a mingw-w64 toolchain: llvm-mingw unpacked to ~/.local/opt/llvm-mingw, or on PATH.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ -d "$HOME/.local/opt/llvm-mingw/bin" ]; then
    PATH="$HOME/.local/opt/llvm-mingw/bin:$PATH"
fi
if ! command -v x86_64-w64-mingw32-gcc >/dev/null; then
    echo "check-windows: no x86_64-w64-mingw32-gcc found; see the README's Releasing section" >&2
    exit 1
fi
rustup target add x86_64-pc-windows-gnu >/dev/null
cargo check --workspace --tests --target x86_64-pc-windows-gnu
