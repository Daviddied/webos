# CI — GitHub Actions

Pipeline : [`.github/workflows/ci.yml`](../.github/workflows/ci.yml).
Déclencheurs : `push` sur `main`, `pull_request`, `workflow_dispatch`.

## Jobs

| Job | Contenu | Gate |
|---|---|---|
| `rust` | `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (61 tests natifs) | bloquant |
| `wasm-test` | `wasm-pack test --headless --chrome crates/webos-wasm` (wasm-bindgen-test dans un vrai navigateur, tests de l'ABI L0 §5.2) | bloquant |
| `build` | installe wasm-pack 0.15.2, `npm ci`, `scripts/build.sh` (wasm release + Vite + budgets §6.4 via `scripts/budget.mjs`), tests Node du drawer (`node --test`), E2E headless `apps/shell/scripts/e2e.mjs` (boot < 5 s, terminal → fichier → agent → F-16, CSP, 0 erreur console), `actions/upload-artifact` du `dist/` | bloquant |
| `deploy` | `main` uniquement, après `build` : `configure-pages` → `upload-pages-artifact` → `deploy-pages` (environnement `github-pages`) | publication |

Équivalents locaux (mêmes commandes) :

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
rustup target add wasm32-unknown-unknown && wasm-pack test --headless --chrome crates/webos-wasm
npm --prefix apps/shell ci && bash scripts/build.sh
(cd apps/assistant-drawer && node --test test/*.test.mjs)
node apps/shell/scripts/e2e.mjs
```

## Budgets §6.4 vérifiés à chaque build

`scripts/build.sh` appelle `scripts/budget.mjs` ; sortie non nulle si un seuil
d'échec est dépassé :

| Indicateur | Cible | Échec |
|---|---|---|
| wasm brut | ≤ 1,5 Mio | > 2,0 Mio |
| wasm gzip | ≤ 600 Kio | > 800 Kio |
| bundle shell JS+CSS gzip | ≤ 250 Kio | > 400 Kio |
| total premier chargement (gzip) | ≤ 1,1 Mio | > 1,6 Mio |

Valeurs mesurées au dernier build : wasm 405 Kio / 166 Kio gzip, shell
36 Kio gzip, total 206 Kio gzip.

Autres budgets suivis : boot → interactif < 5 s (mesuré dans `e2e.mjs`,
assertion bloquante), Lighthouse perf ≥ 80 (mesuré 93 en local, voir
`docs/PERF.md`), couverture `kernel`+`agent-runtime` ≥ 70 % (contexte
`cargo llvm-cov`, non bloquant dans ce pipeline minimal).

## Notes d'implémentation

- **wasm-opt** : le wasm-opt bundlé par wasm-pack 0.15.2 (v130) n'active pas
  les features émises par rustc ≥ 1.96 ; `scripts/build-wasm.sh` (comme
  `scripts/ci.sh`) met en place un wrapper idempotent qui ajoute
  `--enable-bulk-memory-opt --enable-nontrapping-float-to-int --enable-sign-ext
  --enable-reference-types`.
- **wasm-bindgen-test** : `wasm-pack test --headless --chrome` nécessite un
  Chrome + chromedriver compatibles sur le runner ; le job utilise
  `browser-actions/setup-chrome` + `nanasess/setup-chromedriver` et exporte le
  chemin de chromedriver dans `PATH`.
- **E2E** : `e2e.mjs` trouve Chrome via `CHROME_PATH` (défini par
  `setup-chrome`), ou `/usr/bin/google-chrome`, `/usr/bin/chromium`,
  `~/.local/bin/chromium` en local. `DEMO_URL=https://daviddied.github.io/webos/ node scripts/e2e.mjs`
  rejoue le même scénario contre la démo déployée (sans serveur local).
- **Runner stable** : le job `rust` utilise `dtolnay/rust-toolchain@stable`,
  donc la version de clippy peut être plus récente qu'en local (ex. lint
  `chunks_exact_to_as_chunks` apparu en 1.101 : utiliser `slice::as_chunks`).
- **Cache** : `Swatinem/rust-cache@v2` pour `~/.cargo` et `target/` ;
  `actions/setup-node@v4` avec cache npm sur `apps/shell/package-lock.json`.
- **Déploiement** : la branche `main` déclenche `deploy` après un `build`
  vert ; l'URL est `https://<owner>.github.io/<repo>/`. Voir
  `docs/DEPLOIEMENT.md` pour la configuration Pages initiale.
- **Démo** : `docs/demo/webos-demo.{gif,mp4}` est régénérable avec
  `npm --prefix apps/shell run record:demo` (Chromium + ffmpeg requis) ; le
  fichier est versionné pour être visible dans le README sans CI média.
