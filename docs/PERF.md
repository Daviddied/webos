# Notes de performance — Aurora webOS shell (tâche 4)

Mesures réelles, Chromium 159 headless (1440×900, `--disable-gpu`, rendu logiciel),
Linux 7.3.9, node 22.23.1. Script : `npm run acceptance` (`scripts/acceptance.mjs`).

## 1. Budget bundle (carte : ≤ 250 Kio gzip)

Build `vite build` (mesures gzip rapportées par Vite 7) :

| Fichier | brut | gzip |
|---|---|---|
| `index.html` | 2,54 ko | 1,08 ko |
| `assets/index-*.css` (tokens + base + shell) | 45,98 ko | 7,79 ko |
| `assets/index-*.js` (shell complet) | 74,18 ko | 22,81 ko |
| **total page** | **≈ 51 ko** | **≈ 31,7 ko** |

**Budget respecté avec une marge ×7,9** (31,7 ko / 250 ko).

Le noyau WASM est chargé **hors bundle** (`public/kernel/`, import ES dynamique
non bundlé) : 291 181 o brut / 122 215 o gzip (budget noyau distinct, ≤ 600 ko gzip ✓).

## 2. Frame budget 6 fenêtres (carte : P95 ≤ 16 ms, 60 fps)

Phase de mesure : 9 fenêtres ouvertes (3 apps AC1 + 6 apps AC7), 180 frames
échantillonnées après `resetWork()` (mesure ciblée sur la phase) :

| Métrique | Valeur | Lecture |
|---|---|---|
| Delta rAF P50 | 17,20 ms | cadence 60 Hz (plancher vsync 16,7 ms) |
| Delta rAF P95 | 17,50 ms | idem |
| Delta rAF max | 17,60 ms | **aucune frame perdue** (une perte donnerait ≥ 33 ms) |
| **Travail JS/frame P95** | **0,10 ms** | tick noyau + poll_outbox + hostcalls + dispatch DOM |

Méthodologie : le delta entre callbacks rAF est **planché par le vsync 60 Hz**
(16,7 ms même à charge nulle) — « P95 ≤ 16 ms » ne peut donc se lire sur les
intervalles. Le budget frame de la carte est mesuré comme **coût de travail par
frame** dans la boucle hôte (`KernelHost.perfWork`, exposé via
`__webos.perf().work_p95_ms`) : 0,10 ms P95, soit 160× sous le budget 16 ms.
Les intervalles prouvent par ailleurs l'absence de frame drop (max 17,6 ms).

Le rendu DOM + `translate`/`opacity` (aucun layout par frame au repos, aucune
animation pendant la mesure) explique ce coût quasi nul ; les interactions
(drag/resize) coalescent les écritures dans un rAF (`WindowView.raf`), une seule
relecture de géométrie par frame.

## 3. Boot

- Boot complet (glue WASM + instanciation + `boot()` + restauration session) :
  < 1 s sur rendu logiciel (acceptation : `waitForFunction` ≤ 45 s, observé
  ≈ 0,3–0,6 s).
- Kernel tick budget contrat : ≤ 4 ms P95 (garde hôte `sys.tick` — non mesuré
  séparément ici, le travail total frame P95 0,10 ms inclut le tick).

## 4. Lighthouse (critère carte : perf ≥ 80)

Lighthouse 12, catégorie Performance, sur `dist/` servi en local (Chromium 159
headless, rendu logiciel) : **score 93/100** ✓

| Métrique | Valeur |
|---|---|
| First Contentful Paint | 1,6 s |
| Largest Contentful Paint | 3,2 s |
| Speed Index | 1,6 s |
| Total Blocking Time | **0 ms** |
| Cumulative Layout Shift | **0,001** |
| Interactive | 3,2 s |

LCP 3,2 s = révélation du desktop après boot WASM (instanciation noyau +
restauration session) sous rendu logiciel ; TBT 0 ms : aucun blocage main-thread.

## 5. Reproduction

```bash
cd apps/shell
npm install
npm run build
npm run acceptance   # 16 contrôles + captures docs/screenshots/
```

## 6. Mesures du build de livraison (`t_2de3e85b`, 2026-12-28)

Build de production intégrant le runtime d'agent (`crates/webos_wasm_bg.wasm`
avec `agent-runtime`), Chromium 159 headless, 1440×900, rendu logiciel :

| Indicateur | Valeur mesurée | Budget §6.4 (cible / échec) |
|---|---|---|
| wasm brut | 414 518 o (404,8 Kio) | ≤ 1,5 Mio / > 2,0 Mio |
| wasm gzip | 169 477 o (165,5 Kio) | ≤ 600 Kio / > 800 Kio |
| bundle shell JS+CSS gzip | 36 567 o (35,7 Kio) | ≤ 250 Kio / > 400 Kio |
| total premier chargement (gzip) | 210 865 o (205,9 Kio) | ≤ 1,1 Mio / > 1,6 Mio |
| boot → OS interactif (desktop visible) | 515 ms (4 runs : 514–526 ms) | cible ≤ 300 ms sys.ready, acceptation < 5 s |
| erreurs console au boot et pendant le scénario | 0 | 0 |
| travail JS/frame P95 (6 fenêtres) | 0,10 ms | ≤ 16 ms |

Vérification reproductible : `bash scripts/build.sh && node scripts/budget.mjs`
puis `node apps/shell/scripts/e2e.mjs` (sortie `E2E : 6/6 PASS`). Le boot
< 5 s est mesuré par `e2e.mjs` (assertion bloquante).
Lighthouse perf (mesuré 93/100 sur le shell seul, cf. §4) : le build de
livraison ajoute ~5 Kio gzip de JS/CSS et 47 Kio gzip de wasm (runtime agent) ;
aucune régression de peinture attendue (TBT 0 ms, même chargement DOM/CSS).

La démo 60 s (`docs/demo/webos-demo.mp4`, `.gif`) est enregistrée par
`apps/shell/scripts/record-demo.mjs` (CDP `Page.startScreencast` + ffmpeg) :
boot → terminal (`notes.md`) → assistant (« résume notes.md » → `fs.read`) →
« crée un fichier recap.md … » → dialogue F-16 → accord → journal d'audit.