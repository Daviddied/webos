#!/usr/bin/env bash
# Build complet : WASM release + shell Vite + budgets §6.4.
# Usage : scripts/build.sh  (le dossier dist/ est produit dans apps/shell/dist)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

bash "$ROOT/scripts/build-wasm.sh"

echo "==> Build shell (tsc --noEmit && vite build)"
npm --prefix apps/shell run build

echo "==> Budgets shell (§6.4)"
node "$ROOT/scripts/budget.mjs"
