#!/usr/bin/env bash
# Build WASM release du noyau + budget §6.4 + copie dans apps/shell/public/kernel.
# Usage : scripts/build-wasm.sh
# Prérequis : rustup target wasm32-unknown-unknown, wasm-pack 0.15.2 (~/.local/bin).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"

BUDGET_RAW=$((15 * 1024 * 1024 / 10))   # 1,5 Mio — seuil d'échec dur 2,0 Mio
BUDGET_GZIP=$((600 * 1024))             # 600 Kio — seuil d'échec dur 800 Kio
PKG="$ROOT/crates/webos-wasm/pkg"
OUT="$ROOT/apps/shell/public/kernel"

fail() { printf '\033[1;31mÉCHEC : %s\033[0m\n' "$1" >&2; exit 1; }
step() { printf '\n\033[1;34m==> %s\033[0m\n' "$1"; }

command -v cargo     >/dev/null || fail "cargo introuvable (rustup)"
command -v wasm-pack >/dev/null || fail "wasm-pack introuvable — installer dans ~/.local/bin (voir README)"
rustup target list --installed 2>/dev/null | grep -q wasm32-unknown-unknown \
  || fail "cible wasm32-unknown-unknown absente (rustup target add wasm32-unknown-unknown)"

# wasm-opt bundlé v130 n'active pas les features émises par rustc ≥ 1.96
# (bulk-memory, nontrapping-fptoint) et wasm-pack 0.15.2 ignore `wasm-opt = false`.
# Un wrapper idempotent injecte les flags ; sans lui le .wasm cargo reste valide
# (features natives Chrome/Edge ≥ 108, Firefox ≥ 111, Safari ≥ 16.4).
ensure_wasm_opt_wrapper() {
  local bin
  bin="$(ls -d "$HOME"/.cache/.wasm-pack/wasm-opt-*/bin 2>/dev/null | head -1 || true)"
  [ -n "$bin" ] && [ -x "$bin/wasm-opt" ] || { echo "   (cache wasm-opt absent, ignoré)"; return 0; }
  if [ -x "$bin/wasm-opt-real" ]; then echo "   wrapper déjà en place"; return 0; fi
  mv "$bin/wasm-opt" "$bin/wasm-opt-real"
  printf '%s\n' '#!/bin/sh' \
    'exec "$(dirname "$0")/wasm-opt-real" "$@" --enable-bulk-memory-opt --enable-nontrapping-float-to-int --enable-sign-ext --enable-reference-types' \
    > "$bin/wasm-opt"
  chmod +x "$bin/wasm-opt"
  echo "   wrapper wasm-opt créé dans $bin"
}

step "wasm-pack build --release --target web (opt-level=z, lto, strip, wasm-opt -Oz)"
build_pkg() { (cd crates/webos-wasm && wasm-pack build --release --target web --out-dir pkg); }
if ! build_pkg; then
  echo "   build initial en échec (wasm-opt attendu) — mise en place du wrapper puis nouvelle tentative"
  ensure_wasm_opt_wrapper
  build_pkg || fail "wasm-pack build en échec"
fi

[ -f "$PKG/webos_wasm.js" ]      || fail "pkg/webos_wasm.js absent"
[ -f "$PKG/webos_wasm_bg.wasm" ] || fail "pkg/webos_wasm_bg.wasm absent"

step "budget de taille (§6.4)"
RAW=$(wc -c < "$PKG/webos_wasm_bg.wasm")
GZIP=$(gzip -c "$PKG/webos_wasm_bg.wasm" | wc -c)
printf '   wasm brut : %s o (cible ≤ %s, échec > 2,0 Mio)\n' "$RAW" "$BUDGET_RAW"
printf '   wasm gzip : %s o (cible ≤ %s, échec > 800 Kio)\n' "$GZIP" "$BUDGET_GZIP"
[ "$RAW"  -le "$BUDGET_RAW"  ] || fail "binaire brut > 1,5 Mio"
[ "$GZIP" -le "$BUDGET_GZIP" ] || fail "binaire gzip > 600 Kio"

step "copie pkg → apps/shell/public/kernel"
mkdir -p "$OUT"
cp "$PKG/webos_wasm.js" "$PKG/webos_wasm_bg.wasm" "$OUT/"
printf '   %s\n' "$(ls -1 "$OUT" | tr '\n' ' ')"
echo "OK — wasm $RAW o / $GZIP o gzip"
