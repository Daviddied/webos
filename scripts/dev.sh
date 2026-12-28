#!/usr/bin/env bash
# Build + serveur local (commande 3 du README) : http://localhost:4173
# Usage : scripts/dev.sh [--build]  (rebuild toujours par défaut)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

bash "$ROOT/scripts/build.sh"
exec node "$ROOT/apps/shell/scripts/serve.mjs" "${PORT:-4173}"
