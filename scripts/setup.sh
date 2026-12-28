#!/usr/bin/env bash
# Installation des dépendances (commande 2 du README).
# Idempotent : installe la cible WASM, wasm-pack 0.15.2 si absent, puis npm ci.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"

echo "==> Rust : cible wasm32-unknown-unknown"
command -v rustup >/dev/null || { echo "rustup requis (https://rustup.rs)"; exit 1; }
rustup target add wasm32-unknown-unknown >/dev/null

echo "==> wasm-pack 0.15.2"
if command -v wasm-pack >/dev/null; then
  echo "   déjà installé : $(wasm-pack --version)"
else
  mkdir -p "$HOME/.local/bin"
  VER=0.15.2
  TAR="wasm-pack-v${VER}-x86_64-unknown-linux-musl.tar.gz"
  URL="https://github.com/rustwasm/wasm-pack/releases/download/v${VER}/${TAR}"
  curl -fsSL "$URL" | tar xz -C "$HOME/.local/bin" --strip-components=1 \
    "wasm-pack-v${VER}-x86_64-unknown-linux-musl/wasm-pack"
  chmod +x "$HOME/.local/bin/wasm-pack"
  echo "   installé : $(wasm-pack --version)"
fi

echo "==> Dépendances du shell (npm ci)"
npm --prefix apps/shell ci --no-audit --no-fund

echo "OK — lancer ./scripts/dev.sh"
