#!/usr/bin/env bash
# CI locale complète webos (miroir du workflow .github/workflows/ci.yml).
# Enchaîne : fmt, clippy, tests natifs, build WASM+shell, budgets §6.4,
# tests UI assistant-drawer (Node), E2E headless (Chromium si disponible).
# Code de sortie non nul au premier échec. Usage : scripts/ci.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$HOME/.hermes/node/bin:$PATH"

step() { printf '\n\033[1;34m==> %s\033[0m\n' "$1"; }
fail() { printf '\033[1;31mÉCHEC : %s\033[0m\n' "$1" >&2; exit 1; }

command -v cargo     >/dev/null || fail "cargo introuvable"
command -v node      >/dev/null || fail "node introuvable"
command -v wasm-pack >/dev/null || fail "wasm-pack introuvable (lancer ./scripts/setup.sh)"

step "cargo fmt --all -- --check"
cargo fmt --all -- --check || fail "formatage Rust non conforme (cargo fmt --all)"

step "cargo clippy --workspace --all-targets -- -D warnings"
cargo clippy --workspace --all-targets -- -D warnings || fail "clippy en échec"

step "cargo test --workspace"
cargo test --workspace || fail "tests natifs en échec"

step "build WASM release + shell + budgets §6.4"
[ -d apps/shell/node_modules ] || fail "dépendances shell absentes (npm --prefix apps/shell ci)"
bash scripts/build.sh

step "tests UI assistant-drawer (tsc + node --test)"
(cd apps/assistant-drawer && ../shell/node_modules/.bin/tsc -p tsconfig.json && node --test test/*.test.mjs) || fail "tests UI assistant-drawer en échec"

CHROME="${CHROME_PATH:-}"
if [ -z "$CHROME" ]; then
  for c in /usr/bin/google-chrome /usr/bin/google-chrome-stable /usr/bin/chromium /usr/bin/chromium-browser "$HOME/.local/bin/chromium"; do
    [ -x "$c" ] && CHROME="$c" && break
  done
fi
if [ -n "$CHROME" ]; then
  step "E2E headless ($CHROME)"
  CHROME_PATH="$CHROME" node apps/shell/scripts/e2e.mjs || fail "E2E en échec"
else
  echo "   (Chromium absent : E2E ignoré — définir CHROME_PATH)"
fi

step "CI locale : TOUS LES CONTRÔLES PASSENT"
