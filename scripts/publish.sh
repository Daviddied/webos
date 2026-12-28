#!/usr/bin/env bash
# Publication de la démo : crée le dépôt GitHub public (si absent), pousse main,
# active GitHub Pages (source = GitHub Actions) et attend le workflow CI/deploy.
# Usage : scripts/publish.sh   (nécessite `gh auth login` avec scope repo + workflow)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

OWNER="${GITHUB_OWNER:-Daviddied}"
REPO="${GITHUB_REPO:-webos}"
SLUG="$OWNER/$REPO"
BRANCH="${BRANCH:-main}"

command -v gh >/dev/null || { echo "gh CLI requis (https://cli.github.com)"; exit 1; }
gh auth status >/dev/null 2>&1 || { echo "gh non authentifié : lancer 'gh auth login'"; exit 1; }

if gh repo view "$SLUG" >/dev/null 2>&1; then
  echo "==> dépôt $SLUG existant"
  git remote get-url origin >/dev/null 2>&1 || git remote add origin "https://github.com/$SLUG.git"
  git remote set-url origin "https://github.com/$SLUG.git"
  git push -u origin "$BRANCH"
else
  echo "==> création du dépôt public $SLUG + push"
  gh repo create "$SLUG" --public --source=. --remote=origin --push \
    --description "Aurora webOS — micro-noyau Rust/WASM + shell TS + agent IA dans le navigateur (démo : https://$OWNER.github.io/$REPO/)"
fi

echo "==> activation GitHub Pages (source : GitHub Actions)"
gh api -X POST "repos/$SLUG/pages" -f build_type=workflow >/dev/null 2>&1 \
  || gh api -X PUT "repos/$SLUG/pages" -f build_type=workflow >/dev/null 2>&1 \
  || true

echo "==> push déclencheur + attente du workflow CI"
git push origin "$BRANCH" 2>/dev/null || true
RUN_ID="$(gh run list --repo "$SLUG" --branch "$BRANCH" --workflow ci.yml --limit 1 --json databaseId -q '.[0].databaseId')"
echo "    run : https://github.com/$SLUG/actions/runs/$RUN_ID"
gh run watch "$RUN_ID" --repo "$SLUG" --exit-status

echo "OK — démo : https://$OWNER.github.io/$REPO/"
