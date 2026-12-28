# ARCHITECTURE.md — sommaire et linkage

La spécification normative de ce dépôt est [`../ARCHITECTURE.md`](../ARCHITECTURE.md)
(**v1.1, RFC-2**, 1384 lignes, propriété de la tâche 0 `t_793e468b`).
Ce fichier n'est qu'un point d'entrée : en cas de divergence entre le code et
§5 de la spec, **§5 gagne**.

## Où lire quoi dans `../ARCHITECTURE.md`

| Section | Contenu | Implémenté par |
|---|---|---|
| §2–§3 | Arbitrage « blood » (ADR-002) et stack Rust+WASM / TS+Vite (ADR-003) | — |
| §4.1–§4.3 | Vue en couches, rôles, modèle d'exécution coopératif mono-thread (ADR-005) | `crates/*` |
| §4.4–§4.5 | Arborescence du mono-repo, correspondance cartes ↔ livrables | ce dépôt (`t_2de3e85b` compris) |
| §5.1–§5.2 | Identifiants/capacités, ABI L0 (9 exports JSON) | `crates/sys-api`, `crates/webos-wasm` |
| §5.3–§5.4 | Hostcalls, bus 21 topics | `crates/kernel`, `apps/shell/src/bridge/kernel-host.ts` |
| §5.5–§5.7 | IPC, table des 39 syscalls + 22 errno, VFS et persistance | `crates/kernel`, `crates/kernel/src/cli.rs` |
| §5.8–§5.9 | API outils agents (7 outils), contrat agent-runtime | `crates/agent-runtime`, `docs/OUTILS.md` |
| §5.10 | Contrat shell (`AppDefinition`, `AppContext`, session/settings) | `apps/shell/src/bridge/contract.ts`, `docs/AJOUTER-UNE-APP.md` |
| §6.1–§6.6 | Périmètre MVP, budgets chiffrés §6.4, Definition of Done | CI (`scripts/budget.mjs`, `apps/shell/scripts/e2e.mjs`) |
| §7.2.2 | Focus WASM (CSP, COOP/COEP, wasm-opt, MIME, mémoire) | `docs/DEPLOIEMENT.md` |
| §8 | Sécurité : capacités, confirmation humaine (F-16), audit, clés API | `crates/agent-runtime`, `apps/shell/src/chrome/confirm-dialog.ts` |
| §9 | Vérification : tests par couche, fixtures, CI | `docs/CI.md`, `.github/workflows/ci.yml` |
| §10–§13 | ADR, glossaire, sources, changelog | `../ARCHITECTURE.md` |

## Écarts documentés (additifs, tracés sur `t_793e468b`)

- **CSP** : `script-src 'self' 'wasm-unsafe-eval'` — le mot-clé
  `'wasm-unsafe-eval'` est ajouté au minimum contractuel, sinon CSP3 bloque la
  compilation WASM (vérifié Chromium 159).
- **`AppContext.ui.open(appId, args?)`** : extension additive du shell pour
  qu'une app en lance une autre (explorateur → éditeur), signalée sur `t_793e468b`.
- **`AppContext.agent.audit(limit?)`** : wrapper lecture seule du syscall `0x55`
  pour l'onglet Journal du drawer.
- **`provider mock`** : en plus du script « crée un fichier `<nom>.md` … », le
  prompt « résume `<fichier>.md` » déclenche `fs.read` (lecture seule, sans
  confirmation) puis une réponse « Résumé : … » — utilisé par la démo 60 s.
- **`confirm-dialog`** accepte `effect` (nom émis par `agent-runtime`) et
  `effect_class` (nom du contrat) — même valeur.

## Arborescence réalisée

Voir le tableau « Structure du dépôt » du [`README.md`](../README.md) et
`../ARCHITECTURE.md` §4.4. Les ajouts propres à `t_2de3e85b` :
`scripts/{setup,build,dev,build-wasm}.sh`, `scripts/budget.mjs`,
`apps/shell/scripts/{serve,e2e,record-demo}.mjs`,
`apps/shell/public/{_headers,.nojekyll}`, `docs/{CI,DEPLOIEMENT,AJOUTER-UNE-APP,AJOUTER-UN-OUTIL,ARCHITECTURE}.md`,
`docs/demo/webos-demo.{gif,mp4}`, `docs/screenshots/e2e-*.png`,
`.github/workflows/ci.yml`, `design/{SPEC-COMPONENTS.md,tokens.json}`.
