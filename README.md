# Aurora webOS — un OS utilisateur dans un onglet de navigateur

**Micro-noyau Rust compilé en WebAssembly** (tâches coopératives, IPC, bus
d'événements, VFS persistant) + **shell graphique TypeScript/Vite** (gestionnaire
de fenêtres, dock, 6 applications) + **agent IA intégré** (7 outils, boucle
plan→action→observation, confirmation humaine, journal d'audit) — le tout
sans serveur applicatif : tout tourne côté client.

[![CI](https://github.com/Daviddied/webos/actions/workflows/ci.yml/badge.svg)](https://github.com/Daviddied/webos/actions/workflows/ci.yml)

- **Démo en ligne** : https://daviddied.github.io/webos/
- **Démo 60 s** (mode mock, sans clé API) : [`docs/demo/webos-demo.gif`](docs/demo/webos-demo.gif) · [`docs/demo/webos-demo.mp4`](docs/demo/webos-demo.mp4)
- **Architecture normative** : [`ARCHITECTURE.md`](ARCHITECTURE.md) (v1.1, RFC-2) · [sommaire `docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)
- **Outils de l'agent** : [`docs/OUTILS.md`](docs/OUTILS.md)

![Aurora webOS — terminal, assistant et confirmation](docs/screenshots/e2e-03-assistant-resume.png)

---

## Ce que ça fait

| Domaine | Contenu |
|---|---|
| Noyau (`crates/kernel`) | scheduler round-robin coopératif (quantum 5 ms), IPC (channels + bus 21 topics), VFS en mémoire (quota 8 Mio), persistance snapshot binaire `WOS1` + CRC32, CLI 14 commandes (`help ls cd pwd cat echo mkdir touch rm ps kill uptime df tree`) |
| Agent (`crates/agent-runtime`) | boucle plan→action→observation avec streaming, 7 outils (`fs.read fs.write fs.list term.exec ui.notify ui.open_app sys.uptime`), schémas JSON fermés, budgets (12 tours / 24 appels / 32 k tokens), providers `mock` (déterministe, zéro réseau) et `openai_compat` (SSE via `http.fetch`, clé en mémoire seulement), confirmation humaine (F-16), audit `/var/log/agent/audit.jsonl` (digest SHA-256, rotation 500→250) |
| Shell (`apps/shell`) | WM complet (drag, resize 8 bords, snap, z-order, min/max/close, focus clavier), chrome Aurora (dock, menu démarrer, horloge, centre de notifications, thème sombre/clair persisté), 6 apps : terminal, explorateur, éditeur, calculatrice, paramètres, assistant (drawer) |
| Assistant (`apps/assistant-drawer`) | composant TS sans dépendance : fil de conversation, streaming, blocs d'outils repliables, bouton Annuler, onglet Journal d'audit, réglages provider/clé API (avertissement + consentement) |

Preuves mesurées (Chromium headless, build de production) : boot → OS interactif
**≈ 0,5 s**, wasm **405 Kio brut / 166 Kio gzip**, bundle shell **36 Kio gzip**,
total premier chargement **≈ 206 Kio gzip** — budgets §6.4 tenus (voir
`scripts/budget.mjs`). Voir [`docs/PERF.md`](docs/PERF.md) pour les mesures
détaillées (frame P95, Lighthouse).

---

## Démarrer en local — 3 commandes

Prérequis : Linux/macOS, `rustup` (stable ≥ 1.96), `node` ≥ 20, `git`, `curl`.

```bash
git clone https://github.com/Daviddied/webos.git && cd webos
./scripts/setup.sh     # cible wasm32 + wasm-pack 0.15.2 + npm ci (idempotent)
./scripts/dev.sh       # build release WASM + shell, puis http://localhost:4173
```

C'est tout. `scripts/dev.sh` enchaîne `scripts/build.sh` (wasm-pack release
`opt-level=z`+`lto`+`wasm-opt -Oz`, Vite, vérification des budgets) puis sert
`apps/shell/dist` avec les en-têtes de production.

Autres commandes utiles :

```bash
cargo test --workspace                  # 61 tests natifs (kernel, sys-api, agent-runtime)
cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings
bash scripts/ci.sh                      # CI locale : tests + wasm + budgets + tests drawer
npm --prefix apps/shell run e2e          # E2E headless (boot, terminal, agent, F-16)
npm --prefix apps/shell run record:demo  # régénère docs/demo/webos-demo.{gif,mp4}
```

Le provider **mock** est le défaut : la démo et tous les tests fonctionnent
sans clé API ni réseau. Pour brancher un LLM OpenAI-compatible, ouvrir
l'assistant → onglet **Réglages** (la clé reste en mémoire, jamais dans le VFS
ni dans les snapshots ; stockage local uniquement avec consentement explicite).

---

## En-têtes HTTP, COOP/COEP et CSP

- **Pas de `SharedArrayBuffer`, pas de threads** (ADR-005 : mono-thread
  coopératif, quantum 5 ms) → **aucun en-tête COOP/COEP n'est nécessaire**.
  La démo fonctionne sur GitHub Pages, Cloudflare Pages ou n'importe quel
  hébergement statique sans configuration spéciale.
- **CSP servie** (meta dans `index.html` pour GitHub Pages, en-tête
  `Content-Security-Policy` via [`apps/shell/public/_headers`](apps/shell/public/_headers)
  pour Cloudflare Pages / Netlify) :
  ```
  default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https:; img-src 'self' data:; object-src 'none'; base-uri 'none'
  ```
  `'wasm-unsafe-eval'` est requis pour compiler le WebAssembly ; `connect-src
  https:` est requis pour le fetch LLM (`http.fetch`). Détails et procédure
  si v0.2 active les threads (`COOP: same-origin` + `COEP: require-corp`,
  `crossOriginIsolated`, ressources auto-hébergées) :
  [`docs/DEPLOIEMENT.md`](docs/DEPLOIEMENT.md).
- **Stockage** : snapshots OPFS `webos/snapshot.A|B` + `webos/meta`
  (write-behind 500 ms, verrou mono-onglet `navigator.locks`), repli
  IndexedDB puis mémoire ; session/settings dans le VFS (`/home/user/...`).

---

## Documentation

| Document | Contenu |
|---|---|
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | Spécification normative v1.1 : contrats §5 (ABI L0, 39 syscalls, 22 errno, 21 topics, 7 outils), budgets §6.4, risques WASM §7, vérification §9 |
| [`docs/OUTILS.md`](docs/OUTILS.md) | Les 7 outils de l'agent : schémas JSON, handlers, exemples, confirmation, audit |
| [`docs/AJOUTER-UNE-APP.md`](docs/AJOUTER-UNE-APP.md) | Ajouter une application au shell (registre, `AppContext`, exemple complet, test, budget) |
| [`docs/AJOUTER-UN-OUTIL.md`](docs/AJOUTER-UN-OUTIL.md) | Ajouter un outil agent (trait `Tool`, schéma fermé, classe d'effet, capacités, tests, doc) |
| [`docs/DEPLOIEMENT.md`](docs/DEPLOIEMENT.md) | En-têtes, CSP, COOP/COEP, GitHub Pages / Cloudflare Pages, préchargement et écran de boot |
| [`docs/CI.md`](docs/CI.md) | Pipeline GitHub Actions : fmt, clippy, tests natifs, wasm-bindgen-test, budgets, E2E, déploiement |
| [`docs/PERF.md`](docs/PERF.md) | Mesures de performance (frame P95, boot, Lighthouse, tailles) |
| [`design/`](design/) | Tokens (`tokens.json`), spécification des composants (`SPEC-COMPONENTS.md`) |

---

## Structure du dépôt

```
webos/
├── ARCHITECTURE.md              # spec normative (v1.1)
├── crates/
│   ├── sys-api/                 # contrats §5 : Errno, SC_*, types, traits (sans wasm-bindgen)
│   ├── kernel/                  # scheduler, IPC, bus, VFS, CLI, persistance
│   ├── agent-runtime/           # boucle agent, 7 outils, providers mock/openai_compat
│   └── webos-wasm/              # cdylib : ABI L0 (9 exports) — le seul crate WASM
├── apps/
│   ├── shell/                   # Vite + TS : WM, chrome, 6 apps, hôte OPFS/fetch
│   └── assistant-drawer/        # composant drawer agent (TS sans dépendance)
├── design/                      # tokens.json + SPEC-COMPONENTS.md
├── docs/                        # OUTILS.md, guides, PERF, captures, démo 60 s
├── scripts/                     # setup/build/dev/ci/budget (utilisés en local et en CI)
└── .github/workflows/ci.yml     # fmt, clippy, tests, wasm-bindgen-test, build, budgets, E2E, Pages
```

## Licence

MIT — voir [`LICENSE`](LICENSE).
