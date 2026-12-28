# ARCHITECTURE.md — Navigateur-OS `webos`

| Champ | Valeur |
|---|---|
| Version du document | **1.1** (RFC-2 — revue contradictoire intégrée) |
| Date | **2026-12-28** |
| Statut | **Proposition gelée pour implémentation** — normative à partir de §5 |
| Rédacteur | `agent-prompt-architect` — tâche kanban `t_793e468b` |
| Portée | MVP **v0.1.0** (cible 2027-02-01) |
| Documents liés | `design/SPEC-COMPONENTS.md` + `design/tokens.json` (t_d3b006bc), `docs/OUTILS.md` (t_0418cf73), `docs/contracts/fixtures/*.json` (créé par t_4bb3ee21) |
| Nom de code | `webos` (provisoire, cf. ADR-001) |

---

## 0. Comment lire ce document

1. **§5 est NORMATIF.** Les noms de syscalls, numéros, formes JSON, topics d'événements, schémas d'outils et erreurs qui y figurent sont des contrats. Un implémenteur qui s'en écarte casse le travail parallèle des autres cartes.
2. **Ce qui n'est pas spécifié n'est pas interdit, mais n'est pas inventé en silence.** Toute lacune ou contradiction se remonte par un commentaire kanban sur `t_793e468b` (ou un blocage sur sa propre carte si elle empêche d'avancer). Une décision prise localement est ajoutée au §13 (journal des modifications) de la carte concernée.
3. Conventions : **MUST / MUST NOT / SHOULD / MAY** au sens RFC 2119. Les tableaux étiquettent les faits : `[F]` = fait sourcé (§12), `[H]` = hypothèse de travail, `[?]` = incertitude non vérifiée.
4. Les faits périssables (versions, seuils de support navigateur, tarifs, API LLM) sont datés au §12 avec une instruction de revérification. **Ne pas recopier une version sans re-vérifier.**

---

## 1. Contexte, demande et définition du produit

### 1.1 Demande d'origine (verbatim)

> « OS moderne en rust ou blood intégrant l'ia agentique. interface moderne. »
> — tâche racine `t_b1be1c22`, créée le 2026-12-28.

La décomposition ayant produit cette carte a déjà tranché un point implicite : le livrable est un **OS qui tourne dans un navigateur** (interprétation du titre de la tâche racine « construire un OS complet qui tourne dans un navigateur »). Le présent document part de cette interprétation et la rend explicite.

### 1.2 Ce qu'est `webos` — et ce que ce n'est pas

`webos` est un **système d'exploitation utilisateur (user-space) exécuté dans un onglet de navigateur** : un micro-noyau compilé en WebAssembly fournit tâches coopératives, IPC, bus d'événements, système de fichiers virtuel (VFS) persistant et un interpréteur de commandes ; un shell DOM (TypeScript) fournit le bureau, le gestionnaire de fenêtres et les applications ; un runtime d'agent outillé (LLM + 7 outils) permet à un assistant de lire/écrire le VFS, exécuter des commandes et piloter l'UI.

| C'est | Ce n'est pas |
|---|---|
| Un « OS utilisateur » dont le navigateur est le matériel (HAL) | Un OS noyau : pas de ring 0, pas d'accès matériel, pas d'ordonnanceur préemptif |
| Un micro-noyau WASM mono-thread, coopératif, à tas unique | Une VM ou un émulateur (pas d'exécution de binaires natifs) |
| Une sandbox d'applications « de première partie » (v1 : apps intégrées uniquement) | Une plaque tournante multi-utilisateurs ou un service en ligne |
| Un assistant IA **qui agit** via des outils typés et confirmés | Un modèle local embarqué, ni un agent sans garde-fous |

### 1.3 Utilisateur cible et cas d'usage v1

- **Utilisateur unique**, sur desktop (clavier + souris), un seul onglet actif, données locales dans le navigateur.
- Cas d'usage de démonstration (scénario de 60 s, carte `t_2de3e85b`) : booter → ouvrir le terminal → créer un fichier → demander à l'agent de le résumer → observer le fichier créé/modifié dans l'explorateur.
- Le critère d'« interface moderne » est délégué au design system (`t_d3b006bc`) : le présent document ne fixe que les **contrats** que l'UI consomme.

### 1.4 Hypothèses retenues `[H]` (aucune ne bloque ; chacune est révisable)

| ID | Hypothèse | Base | Si fausse |
|---|---|---|---|
| H-01 | Utilisateur unique, données 100 % locales, pas de backend en v1 | Demande + « tourne dans un navigateur » | Le modèle de menuisier et de comptes changerait (§5.1) |
| H-02 | Desktop d'abord ; tablette = adaptation responsive minimale | Design system (t_d3b006bc, « responsive desktop/tablette ») | Scope mobile repoussé |
| H-03 | UI en français uniquement en v1 | Demande en français | i18n v2 |
| H-04 | LLM appelé **directement depuis le navigateur** (clé fournie par l'utilisateur) + provider `mock` pour CI/démo hors-ligne | Pas de backend autorisé (H-01) | Proxy optionnel v2 |
| H-05 | Mono-onglet (verrou d'écriture navigateur), mono-thread | §7 | — |
| H-06 | « IA agentique » = assistant qui appelle des **outils** sur l'OS (pas de fine-tuning, pas de modèle embarqué) | Carte `t_0418cf73` | — |
| H-07 | Navigateurs cibles : Chrome/Edge ≥ 108, Firefox ≥ 111, Safari ≥ 16.4 | §7.3 (OPFS) | Fallback IndexedDB |
| H-08 | Licence MIT, dépôt mono-repo | Standard écosystème Rust/JS | — |

---

## 2. Ambiguïté « blood » : hypothèses et décision

### 2.1 Ce que « blood » peut vouloir dire

| ID | Lecture | Vraisemblance | Preuve / indice |
|---|---|---|---|
| **H1** | Le langage de programmation **Blood** (`anomalyco/blood`, blood-lang.org), présenté comme « A stupidly fast language for building anything », compilant natif **et WebAssembly** | **élevée (≈ 90 %)** | Dépôt public créé le **2026-12-12**, 19 514 étoiles, 3 558 issues ouvertes au 2026-12-28 ; la demande date du 2026-12-28 — 16 jours après le lancement `[F]` |
| H2 | Coquille / dictée vocale pour **Blazor** (WebAssembly .NET) | faible | Aucun lien avec « Rust ou … » `[H]` |
| H3 | Coquille pour **Bun** (runtime JS) | faible | Bun n'est pas un langage de noyau `[H]` |
| H4 | Coquille pour **Zig** / **Go** / **C++** | faible | Ce sont les alternatives classiques, traitées en §3 `[H]` |
| H5 | Nom de code d'un projet personnel de l'auteur | très faible | Aucun autre élément dans la tâche racine `[H]` |
| H6 | « blood » = « Bloodshed » (IDE Dev-C++ historique) | très faible | Obsolète `[H]` |

### 2.2 Évaluation de H1 : Blood comme langage du noyau

**Faits constatés à la source (2026-12-28)** `[F]` :

- Blood se compile vers `wasm32-unknown-unknown` (cible `wasm32-unknown`, testée en CI via le job `ui-preview`, nécessite `wasm-ld`) et vers `wasm32-wasip1`.
- Positionnement éditeur : « early **pre-alpha** », « will change a lot, with **no backward compatibility before 1.0** », « ownership checker has **known gaps** », « cryptography and TLS are **unaudited**. **Do not use them in production.** »
- Dépôt : **3 558 issues ouvertes**, « we're not taking outside pull requests », une seule version publique récente (0.0.x), compilateur auto-hébergé écrit en Blood.
- Revendication de taille : module WASM « 25 % à 27 % plus petit que la version Rust après gzip » sur **leur** benchmark — non reproduit indépendamment `[?]`.
- Aucune documentation d'un équivalent `wasm-bindgen` (génération de glue JS typée, `web-sys`, tests navigateur) n'apparaît dans le README ni dans `docs/targets.md` `[?]` (absence de preuve ≠ preuve d'absence ; à vérifier avant toute bascule).
- Contraintes de plateforme : macOS 15+ Apple Silicon / Linux x86-64/arm64 (glibc 2.27+, Clang 16+) / Windows expérimental ; **pas de support musl natif** ; installation par `curl | sh`.

**Lecture retenue** : « blood » désigne très probablement le langage Blood (H1). Le « ou » de la demande exprime une hésitation entre **Rust** (valeur sûre) et **Blood** (nouveauté très médiatisée).

### 2.3 Décision (ADR-002) — tranchée

- **Le langage du noyau est Rust stable pour le MVP v0.1.** Blood **n'est pas retenu** pour v1 : pré-alpha vieille de 16 jours, compatibilité ascendante non garantie avant 1.0, trous connus dans le vérificateur d'ownership, pas d'écosystème d'interopérabilité WASM/JS documenté, dépôt fermé aux contributions externes, pas de support musl (hors-sujet ici mais signe de jeunesse).
- **Blood reste en veille** (point trimestriel, prochaine revue **2027-03-31**). Conditions cumulatives de bascule (toutes requises) : version ≥ 1.0 ou politique de compatibilité annoncée ; équivalent documenté et testé de `wasm-bindgen` (imports JS, callbacks, tests navigateur) ; ≥ 6 mois sans changement de sémantique ; `wasm32-unknown` avec un vrai exemple « DOM + WASM » maintenu ; un membre de l'équipe (ou un agent) capable de compiler un prototype de 500 lignes sans blocage.
- **Réduction du risque si bascule** : les contrats (§5) sont **indépendants du langage** (JSON, numéros de syscall, topics). Le noyau et l'agent sont isolés derrière `crates/sys-api` + l'ABI L0. Le shell TypeScript et l'hôte (OPFS, fetch) ne changent pas. Portage estimé : réécriture de `kernel` + `agent-runtime`, sans toucher `apps/shell` ni `docs/contracts/`.
- **Ce que cela coûte** : on renonce pour v1 au « 25–27 % plus petit » revendiqué et aux services déclarés de Blood ; en échange on gagne `wasm-bindgen` (0.2.131 au 2026-12-24), `wasm-pack` (0.15.2 au 2026-12-16), `wasm-bindgen-test`, `web-sys`, `serde`, la stabilité de la toolchain stable et une documentation abondante.

---

## 3. Arbitrage de stack (ADR-003)

### 3.1 Critères et pondérations

| Critère | Poids | Ce que l'on mesure |
|---|---|---|
| Écosystème WASM | 25 | binding JS/Rust, tests navigateur, outillage de build, bibliothèques disponibles |
| Maintenabilité | 20 | lisibilité, outillage d'analyse, testabilité native, surface de couplage |
| Disponibilité des bindings IA | 15 | SDK/HTTP/JSON, streaming SSE, exemples, types d'outils (JSON Schema) |
| Performance d'exécution | 15 | latence des syscalls, débit du VFS, coût entrée/sortie WASM↔JS |
| Taille du binaire WASM | 10 | poids du module release (non gzip puis gzip) |
| Maturité / risque projet | 10 | stabilité du langage, docs, versions, talents |
| Sécurité mémoire | 5 | garanties de sûreté du langage, isolation |

### 3.2 Options évaluées

| Option | Description | Note /5 | Pondéré |
|---|---|---|---|
| **A. Rust + WASM, shell DOM en TS** *(retenue)* | Noyau/agents Rust (`wasm32-unknown-unknown`, `wasm-bindgen`, `wasm-pack`), shell TypeScript + Vite consommant une ABI JSON ; réseau et OPFS dans l'hôte TS | éco 5 · maint 4 · IA 5 · perf 5 · taille 3 · maturité 5 · sécu 5 | **4,60** |
| B. Rust + WASM, shell en Rust (`web-sys`/framework) | Tout en Rust, y compris le DOM | éco 5 · maint 3 · IA 4 · perf 4 · taille 3 · maturité 5 · sécu 5 | 4,10 |
| C. Blood + WASM | Voir §2 | éco 1 · maint 2 · IA 1 · perf 5 · taille 4 · maturité 1 · sécu 4 | 2,25 |
| D. Zig + WASM | `wasm32-freestanding`/`wasi`, glue JS manuelle | éco 2 · maint 3 · IA 1 · perf 5 · taille 4 · maturité 3 · sécu 4 | 2,90 |
| E. TypeScript seul (kernel en TS) | « OS » simulé en JS | éco 1 · maint 5 · IA 5 · perf 2 · taille 5 · maturité 5 · sécu 1 | 3,35 |

*Détail A* : (5×25 + 4×20 + 5×15 + 5×15 + 3×10 + 5×10 + 5×5) / 100 = 4,60. Pondération × note, divisé par 100. Les notes sont des jugements d'architecte datés, pas des mesures ; le critère qui tranche est **écosystème WASM (25 %)** où Blood et Zig obtiennent 1–2, et **maturité** où Blood 1.

### 3.3 Décision

**Stack retenue : hybride A.**

| Couche | Langage | Justification |
|---|---|---|
| `crates/sys-api` | Rust (lib, **sans** `wasm-bindgen`) | Contrats compilables et testables en natif ; partagé par kernel et agent-runtime |
| `crates/kernel` | Rust → WASM (`wasm32-unknown-unknown`) | État + scheduler + VFS ; bénéficie de `serde`, `wasm-bindgen-test` ; portable hors navigateur pour les tests |
| `crates/agent-runtime` | Rust → WASM (même binaire) | Boucle d'agent typée, validateur JSON Schema, appel HTTP via le trait `Host` (mockable en natif) |
| `crates/webos-wasm` | Rust `cdylib` | Adaptateur unique : expose l'ABI v1 (§5.2) ; **seul** crate compilé en WASM |
| `apps/shell` | TypeScript + Vite | DOM/CSS/animations = zone où TS a zéro friction ; pas de framework lourd en v1 ; hôte OPFS + fetch |
| `design/`, `docs/` | Markdown, JSON, HTML | Design system, contrats, ADR |

**Écartés et pourquoi** :
- **B (tout Rust, `web-sys`)** : `web-sys`/framework DOM alourdit le WASM et le temps de compilation, dégrade la DX UI et pousse la taille au-delà du budget ; écarté.
- **C (Blood)** : pré-alpha, voir §2.
- **D (Zig)** : pas d'équivalent `wasm-bindgen` mature documenté, glue JS à écrire à la main, écosystème JSON/HTTP/LLM quasi inexistant côté wasm, langage encore en ruptures fréquentes `[?]`.
- **E (TypeScript seul)** : pas de frontière mémoire/isolation, « noyau » non crédible, pas de réel apport de WASM ; le shell TS retenu récupère tout ce qu'il y a de bon dans E sans ses défauts.

### 3.4 Conséquences et critères de réexamen (kill criteria)

- **Version épinglées au 2026-12-28** `[F]` : `wasm-bindgen 0.2.131` (publiée 2026-12-24), `wasm-pack 0.15.2` (publiée 2026-12-16), Rust stable ≥ 1.81 (MSRV de wasm-bindgen), `wasm32-unknown-unknown` stable, pas de nightly en v1. **Toute mise à jour passe par `Cargo.lock` + revérification crates.io (§12).**
- **Pas de `std::thread`**, pas de SAB, pas de COOP/COEP en v1 (cf. ADR-005 et §7).
- **Reexamen si** : WASM release > 2,0 Mo malgré `opt-level="z"` + `lto` + `wasm-opt` ; tick noyau P95 > 8 ms avec 6 fenêtres ; ou Blood satisfait les 5 conditions de bascule du §2.3.

---

## 4. Architecture

### 4.1 Vue en couches

```mermaid
flowchart TB
  subgraph BR["Navigateur — HAL / hôte (non fiable pour le noyau)"]
    UI["apps/shell (TypeScript + Vite)<br/>WM · dock · apps · drawer agent"]
    HOST["Host TS<br/>tick rAF · outbox · hostcalls<br/>OPFS/IndexedDB · fetch LLM (SSE)"]
    UI --> HOST
  end
  subgraph WASM["webos.wasm — Rust, wasm32-unknown-unknown, mono-thread"]
    ABI["webos-wasm (cdylib)<br/>ABI v1 JSON : syscall · tick · outbox · hostcall"]
    AG["agent-runtime<br/>boucle agent · registre d'outils · LlmProvider"]
    K["kernel<br/>scheduler coopératif · IPC · bus · VFS · CLI · persistance"]
    SA["sys-api — CONTRATS<br/>types · Errno · SC_* · traits Host / SysApi"]
    ABI --> AG
    ABI --> K
    AG --> SA
    K --> SA
  end
  HOST <-->|"syscall(nr, args_json) → reply_json<br/>poll_outbox() · complete_hostcall()"| ABI
```

```
┌──────────────────────────── Navigateur ────────────────────────────┐
│  apps/shell (TS)   : WM, dock, terminal, files, editor, calc,      │
│                      settings, drawer assistant, notifications     │
│  Host TS           : boucle rAF, exécution des hostcalls,          │
│                      snapshot OPFS, fetch LLM                      │
├──────────────────────────── interface (ABI v1, JSON) ──────────────┤
│  webos.wasm                                                        │
│   ├─ webos-wasm : adaptateur                                   │
│   ├─ agent-runtime : boucle agent, outils, LlmProvider        │
│   ├─ kernel : scheduler, IPC, bus, VFS, CLI, persistance       │
│   └─ sys-api : types + traits + constantes (contrats)          │
└────────────────────────────────────────────────────────────────────┘
```

### 4.2 Rôles des couches

| Couche | Responsabilité | N'a pas le droit de |
|---|---|---|
| `apps/shell` (TS) | DOM, CSS, focus clavier, drag/resize, persistance de session UI, rendu des événements, dialogues de confirmation | D'accéder au WASM autrement que par l'ABI v1 ; de muter le VFS directement (passe par les syscalls) |
| Host (TS) | `tick(now_ms)` via `requestAnimationFrame`, exécution des hostcalls (`storage.*`, `http.fetch`), clé API en mémoire, `navigator.locks` | De contenir une logique métier OS (le noyau ne doit pas dépendre de règles écrites dans l'hôte) |
| `webos-wasm` | Adaptation JSON ↔ types Rust, exposition des exports, `panic = abort` | De logique propre |
| `agent-runtime` | Session d'agent, boucle plan→outil→observation, validation des arguments, confirmation, audit | De toucher au DOM ni au réseau directement (passe par `Host` et par `kernel`) |
| `kernel` | Tâches, ordonnanceur coopératif, IPC, bus, VFS, cache d'écriture, interpréteur CLI, capacités | De connaître le DOM, `Date`, `fetch`, `Math.random` |
| `sys-api` | Types, erreurs, numéros de syscall, traits `Host`/`SysApi`, schémas d'outils | De dépendre de `wasm-bindgen` (tests natifs) |

### 4.3 Modèle d'exécution (ADR-005)

- **Un seul fil d'exécution.** Le noyau est une machine à états synchrone. Le shell appelle `tick(now_ms)` à chaque image (`requestAnimationFrame`, ≈ 60 Hz). Chaque `tick` exécute au plus **8 ms** de travail (budget mesuré avec l'horloge de l'hôte) et **1 quantum de 5 ms** ou un `yield` par tâche.
- **Ordonnanceur coopératif** round-robin : états `Ready`, `Running`, `Blocked(raison)`, `Zombie`. Aucune préemption : une tâche qui boucle sans `yield` gèle le noyau → l'hôte mesure la durée de `tick()` et affiche une notification `warn` si elle dépasse 50 ms ; le noyau émet `sys.watchdog { tick_ms, pid, name }` à l'entrée du tick suivant si `now_ms − last_tick_entry_ms > 50` (pid/name = dernière tâche servie).
- **Pas de « traps » matériels.** WASM n'a pas de mécanisme d'exceptions système : l'équivalent d'un trap est l'instruction `unreachable` produite par un panic Rust (`panic = "abort"`). Un trap est **fatal** pour l'instance WASM : le host l'attrape (`RuntimeError` JS), journalise, recharge l'instance et restaure le dernier snapshot valide (§7 R-05).
- **Communication avec l'extérieur** : uniquement par *hostcalls* (noyau→hôte, asynchrones du point de vue de JS) et par l'*outbox* lue par le shell après chaque `tick`.
- **Déterminisme** : le noyau ne lit jamais l'horloge ni le hasard de la plateforme ; `boot_ms`, l'horloge à chaque `tick` et une graine PRNG lui sont fournis par l'hôte (§5.2). Les tests natifs injectent une horloge factice.

```mermaid
sequenceDiagram
  participant S as Shell / Host (TS)
  participant K as webos.wasm
  S->>S: lit webos/meta, puis le slot actif webos/snapshot.<A|B> (OPFS)
  S->>K: boot(cfg_json, snapshot)
  K-->>S: BootReport + outbox [sys.ready]
  loop chaque image (requestAnimationFrame)
    S->>K: tick(now_ms)
    S->>K: poll_outbox()
    K-->>S: [hostcall…, event…]
    S->>S: exécute hostcalls (storage.write, http.fetch, log.emit)
    S-->>K: complete_hostcall(call_id, result_json) ou progress_hostcall(...)
    K->>K: reprend la tâche en attente au prochain tick
  end
  S->>K: snapshot() → écriture débouncée dans OPFS (write-behind)
```

**Règles de non-réentrance (MUST)** : le host ne rappelle aucun export du noyau depuis l'exécution d'un export (pas de `tick` dans `syscall`, pas de `syscall` dans `poll_outbox`). Les hostcalls sont exécutés **hors** de l'appel WASM (après `poll_outbox`).

### 4.4 Arborescence du mono-repo

```
webos/
├── ARCHITECTURE.md              # ce document (normatif §5)
├── README.md                    # qu'est-ce que c'est, démarrage 3 commandes, capture   [t_2de3e85b]
├── Cargo.toml                   # workspace Rust
├── rust-toolchain.toml          # stable épinglée + target wasm32-unknown-unknown
├── crates/
│   ├── sys-api/                 # CONTRATS §5 : types, Errno, SC_*, traits Host/SysApi, schémas   [t_4bb3ee21]
│   ├── kernel/                  # scheduler, IPC, bus, VFS, CLI, persistance (lib + tests natifs)   [t_4bb3ee21]
│   ├── agent-runtime/           # boucle agent, 7 outils, LlmProvider mock/openai_compat            [t_0418cf73]
│   └── webos-wasm/              # cdylib : expose l'ABI v1 ; le SEUL crate WASM                     [t_4bb3ee21 + t_0418cf73]
├── apps/
│   └── shell/                   # Vite + TS : WM, dock, apps, drawer agent, host (OPFS, fetch)      [t_63780a2f]
│       ├── index.html
│       ├── src/main.ts          # bootstrap : boot(), boucle rAF, outbox, hostcalls
│       ├── src/shell/           # window-manager.ts, dock.ts, notifications.ts, session.ts
│       ├── src/apps/            # terminal/, files/, editor/, calc/, settings/, assistant/
│       ├── src/host/            # opfs-store.ts, llm-fetch.ts, locks.ts, mock-kernel.ts (dev)
│       └── src/bridge/          # webos-abi.ts (types §5.2), syscall.ts
├── design/                      # tokens.json, SPEC-COMPONENTS.md, maquettes PNG/SVG             [t_d3b006bc]
├── docs/
│   ├── ARCHITECTURE.md → lien vers ../ARCHITECTURE.md
│   ├── OUTILS.md                # schémas des 7 outils + exemples                                   [t_0418cf73]
│   ├── contracts/
│   │   ├── abi-v1.json          # constantes : ABI_VERSION, SC_*, topics, errno (source lisible)
│   │   └── fixtures/            # CT-01..CT-14 : paires entrée/sortie JSON partagées Rust↔TS       [t_4bb3ee21]
│   ├── adr/                     # copies §10 en fichiers datés
│   └── demo/                    # GIF/vidéo 60 s                                                     [t_2de3e85b]
└── .github/workflows/ci.yml     # fmt, clippy, cargo test, wasm-bindgen-test, build, taille         [t_2de3e85b]
```

### 4.5 Correspondance cartes kanban ↔ livrables

| Carte | Titre | Livrable contractuel | Contrats consommés (§5) |
|---|---|---|---|
| `t_793e468b` | Architecture (cette carte) | `ARCHITECTURE.md` v1.0 | — (les définit) |
| `t_d3b006bc` | Maquettes & design system | `design/` | §5.10 (AppDef, AppContext : props et états attendus) |
| `t_4bb3ee21` | Noyau Rust/WASM | `crates/sys-api`, `crates/kernel`, `crates/webos-wasm`, fixtures | §5.1–5.8, §5.11 |
| `t_63780a2f` | Shell graphique | `apps/shell` | §5.2, §5.4, §5.9, §5.10 |
| `t_0418cf73` | Runtime d'agent | `crates/agent-runtime`, panneau assistant, `docs/OUTILS.md` | §5.5, §5.6 (0x50–0x55, 0x60), §5.8 (propriétaire), §5.9, §5.11 |
| `t_2de3e85b` | Démo, CI, déploiement | build, CI, URL, docs, vidéo | §4.4, §7, §9.3 |

> **Réconciliation (ADR-010)** : la carte `t_63780a2f` mentionne un « crate/app-shell ». La décision retenue est **`apps/shell` en TypeScript** (aucun crate Rust pour le DOM), pour les raisons du §3.3. Un implémenteur de `t_63780a2f` qui lit une exigence « crate » dans sa carte doit appliquer la présente décision, ne pas bloquer pour ce seul motif, et le noter dans son compte rendu.

---

## 5. Contrats d'interface (NORMATIF)

> **Source d'autorité** : ce §5 fait foi. Les constantes sont dupliquées dans `docs/contracts/abi-v1.json` et les cas de test dans `docs/contracts/fixtures/`. En cas de divergence entre le code et §5, **§5 gagne** et le code est corrigé (ou §5 est amendé par le §5.11).
> **Audit de complétude** : chaque identifiant cité dans une carte en aval (`spawn`, `send`, `fs::*`, `on_event`, `fs.read`, `fs.write`, `fs.list`, `term.exec`, `ui.notify`, `ui.open_app`, `sys.uptime`, `LlmProvider`, `OPFS`, `COOP/COEP`) a une entrée dans les tableaux ci-dessous (§9.4).

### 5.0 Principes

| Règle | Énoncé |
|---|---|
| 5.0.1 Versionnement | `ABI_VERSION = 1`. Toute évolution **additive** (nouveau syscall, nouveau topic, nouveau champ optionnel) reste en v1 et est documentée au §13. Tout **breaking change** (renommage, suppression, changement de type/numéro) exige `ABI_VERSION = 2`, nouveaux fixtures, et mise à jour simultanée de `apps/shell`. |
| 5.0.2 Encodage | JSON UTF-8, clés `snake_case`, champs inconnus **ignorés** en lecture (forward-compatible). Octets binaires en **base64** standard avec padding. Limites : requête syscall ≤ 1 Mio, message IPC ≤ 64 Kio, payload d'événement ≤ 16 Kio. Taille dépassée → `E2BIG` ; quota VFS/fichier → `EQUOTA` (voir §5.7.3 pour l'atomicité). |
| 5.0.3 Erreurs | Un seul modèle : `Errno` (code numérique stable, jamais réutilisé, table ci-dessous) + message humain. Jamais de code d'erreur spécifique à un outil dans le noyau. |
| 5.0.4 Règles d'identité | Les identifiants (`Pid`, `Fd`, `ChannelId`, `SubId`, `HostCallId`) sont des `u32`/`u64` **opaques**. Un identifiant fermé n'est jamais réattribué dans la même session. `Pid 0` = hôte/noyau, `Pid 1` = `init`, protégés : `kill` → `EPERM`. |
| 5.0.5 Origine | Toute requête porte une origine implicite : **Hôte** (appel `syscall()` depuis le shell : toutes capacités) ou **Tâche** (appel interne depuis une tâche du noyau : capacités déclarées au `spawn`). L'hôte ne peut appeler que les syscalls marqués « Hôte » ou « Tous ». |
| 5.0.6 Temps | Le noyau ne lit **jamais** l'horloge de la plateforme. `boot_ms`, `tick(now_ms)` et la graine PRNG sont fournis par l'hôte (millisecondes epoch UTC). Définition unique : `uptime_ms = max(uptime_précédent, now_ms − boot_ms)` (borne basse 0, monotone). |
| 5.0.7 Concurrence | Mono-thread, coopératif. Un syscall est **synchrone** (jamais de portée `Promise`) : soit il s'exécute, soit il bloque la tâche appelante (origin = Tâche) et il est repris au tick suivant. |

#### Table des `Errno` (numéros stables)

| Code | Nom | Signification | Code | Nom | Signification |
|---|---|---|---|---|---|
| 0 | `OK` | succès | 12 | `EACCES` | capacité manquante |
| 1 | `EPERM` | opération interdite (identifiant protégé, origine non autorisée) | 13 | `EEXIST` | existe déjà |
| 2 | `ENOENT` | identifiant/chemin inconnu | 14 | `ENOTDIR` | composant intermédiaire n'est pas un dossier |
| 3 | `EIO` | erreur d'E/S (hôte, stockage) | 15 | `EISDIR` | opération fichier sur un dossier |
| 4 | `EBADF` | `Fd` invalide ou fermé | 16 | `ENAMETOOLONG` | chemin > 256 octets ou nom > 64 octets |
| 5 | `ENOMEM` | mémoire/quota de tâches épuisé | 17 | `EPROTO` | réponse d'hôte ou message malformé |
| 6 | `EINVAL` | argument invalide | 18 | `ECANCELED` | opération annulée (channel fermé) |
| 7 | `ENOSPC` | stockage de l'hôte plein | 19 | `EQUOTA` | quota interne du noyau dépassé (VFS, taille d'outil) |
| 8 | `ENOSYS` | syscall inconnu pour cette version | 20 | `ENOTSUP` | fonctionnalité non supportée |
| 9 | `EBUSY` | ressource occupée (fichier ouvert, tour en cours) | 21 | `E2BIG` | taille maximale dépassée |
| 10 | `ETIMEDOUT` | délai expiré | 22 | `EAGAIN` | non bloquant : ressource temporairement indisponible |
| 11 | `EPIPE` | canal fermé en écriture | | | |

### 5.1 Identifiants et capacités

```rust
// crates/sys-api/src/lib.rs (extrait normatif des noms)
pub const ABI_VERSION: u32 = 1;
pub type Pid = u32; pub type Fd = u32; pub type ChannelId = u32; pub type SubId = u32;
pub type HostCallId = u64;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    #[serde(rename = "fs.read")]       FsRead,
    #[serde(rename = "fs.write")]      FsWrite,
    #[serde(rename = "fs.admin")]      FsAdmin,
    #[serde(rename = "term.exec")]     TermExec,
    #[serde(rename = "ui.control")]    UiControl,
    #[serde(rename = "net.llm")]       NetLlm,
    #[serde(rename = "agent.control")] AgentControl,
}

// Valeurs JSON de EffectClass : "read_only" | "mutating" | "network" | "ui_control"
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq)]
pub enum EffectClass {
    #[serde(rename = "read_only")]   ReadOnly,
    #[serde(rename = "mutating")]    Mutating,
    #[serde(rename = "network")]     Network,
    #[serde(rename = "ui_control")]  UiControl,
}

#[derive(Debug, Clone)]
pub struct SysError { pub code: Errno, pub message: String }
pub type SysResult<T> = Result<T, SysError>;
```

| Capacité (JSON) | Autorise | Hôte | `agent.session` (défaut) | `init` |
|---|---|---|---|---|
| `fs.read` | `fs_open` en lecture, `fs_read`, `fs_stat`, `fs_list`, `fs_watch` | ✅ | ✅ | ❌ |
| `fs.write` | `fs_open` en écriture, `fs_write`, `fs_close` | ✅ | ✅ (outils confirmés) | ❌ |
| `fs.admin` | `fs_mkdir`, `fs_rm`, `fs_rename` | ✅ | ❌ | ❌ |
| `term.exec` | `term_exec` | ✅ | ✅ | ❌ |
| `ui.control` | publication des topics `ui.*` | ✅ | ✅ | ❌ |
| `net.llm` | hostcall `http.fetch` | ✅ | ✅ | ❌ |
| `agent.control` | `agent_configure`, `agent_send`, `agent_cancel`, `agent_confirm` | ✅ | ❌ | ❌ |

- Les capacités sont **propagées** au `spawn` (jamais élargies par un appelant). Toute capacité hors de la liste autorisée pour le `kind` → `EPERM`.
- **Honnêteté** : ces capacités sont une barrière de *défense en profondeur* contre les **bugs de l'agent** (même espace mémoire WASM). Ce ne sont **pas** une sandbox contre du code hostile — d'où le « pas d'applications tierces en v1 » (§6.2).
- `auto_approve` (dans `agent_configure`, 0x50) n'accepte que des valeurs JSON de `EffectClass` ; toute autre valeur → `EINVAL`.

### 5.2 ABI L0 — frontière JS ↔ WASM (contrat le plus critique)

Exports de `crates/webos-wasm` (nommage `wasm_bindgen`, chaînes JSON). **Aucun autre export public n'est contractuel** ; les fonctions internes `__…` peuvent changer.

```ts
// apps/shell/src/bridge/webos-abi.ts — copie contractuelle
export const ABI_VERSION = 1;

export interface WebosKernelExports {
  /** 1 — version d'ABI supportée. */
  abi_version(): number;
  /** semver du build, ex. "0.1.0". */
  version(): string;
  /** Initialise le noyau. cfgJson: BootConfig. snapshot: BootSnapshot binaire | null. */
  boot(cfgJson: string, snapshot: Uint8Array | null): string; // → BootReport JSON
  /** Avance le noyau d'un quantum d'ordonnancement. now_ms = horloge murale (performance.timeOrigin + now). */
  tick(nowMs: number): void;
  /** Appel système : nr = numéro §5.6, argsJson = objet JSON. Retourne un SysReply JSON. */
  syscall(nr: number, argsJson: string): string;
  /** Vide l'outbox dans l'ordre. Retourne HostEffect[] JSON. */
  poll_outbox(): string;
  /** Termine un hostcall (résultat = HostResult JSON). Invalide si call_id inconnu (ignoré, loggué). */
  complete_hostcall(callId: number, resultJson: string): void;
  /** Progression d'un hostcall de streaming (`http.fetch` `stream:true`) : `{"chunk_b64": "<octets SSE bruts>"}`. Invalide hors streaming. */
  progress_hostcall(callId: number, progressJson: string): void;
  /** Sérialise l'état complet du noyau (pour OPFS). Taille ≤ 12 Mio en v1. */
  snapshot(): Uint8Array;
}

export type SysReply =
  | { ok: true; data: unknown }
  | { ok: false; err: { code: number; name: string; message: string } };

export interface HostEffect {
  seq: number;                                  // monotone croissant, par session
  type: "hostcall" | "event";
  // type === "hostcall" :
  call_id?: number;                             // HostCallId
  op?: "storage.write" | "storage.delete" | "storage.list" | "storage.read"
     | "http.fetch" | "log.emit";
  args?: unknown;                               // cf. §5.3
  // type === "event" :
  sub_id?: number;                              // SubId renvoyé par bus_subscribe(sink="host")
  topic?: string;
  payload?: unknown;
  ts_ms?: number;                               // uptime_ms de l'émission
}

export interface BootConfig {
  abi: 1;
  boot_ms: number;            // horloge murale à l'instant du boot (ms epoch)
  seed_b64: string;           // 16 octets, graine PRNG (crypto.getRandomValues)
  tz_offset_min: number;      // minutes vs UTC, pour l'horloge affichée
  limits?: Limits;
}
export interface Limits {
  max_tasks: number;          // défaut 64
  max_vfs_bytes: number;      // défaut 8 388 608 (8 Mio)
  max_file_bytes: number;     // défaut 524 288 (512 Kio)
  max_mem_bytes: number;      // défaut 268 435 456 (256 Mio) — plafond mémoire linéaire
}
export interface BootReport {
  ok: boolean;                // false seulement si boot() refusé (déjà booté, abi incompatible)
  error?: { code: string; message: string };  // ex. { code: "ALREADY_BOOTED" }
  abi: 1; version: string;
  restored: boolean;          // true si snapshot appliqué
  generation: number;         // génération VFS après restauration (0 si boot initial)
  files: number; bytes: number;
  warnings: BootWarning[];    // sous-ensemble de la liste ci-dessous
}
export type BootWarning =
  | "snapshot_missing" | "snapshot_checksum_mismatch" | "snapshot_abi_mismatch"
  | "limits_clamped" | "read_only_other_tab" | "already_booted";
```

**Règles d'exécution (MUST)** :

1. `boot()` est appelé **une seule fois** ; un second appel retourne `{ ok: false, error: { code: "ALREADY_BOOTED", message: … }, warnings: ["already_booted"] }` sans effet de bord.
2. `syscall`, `tick`, `poll_outbox`, `snapshot` sont **synchrones** et ne doivent jamais être rappelés depuis l'intérieur d'un autre export (non-réentrance).
3. `poll_outbox()` est appelé au moins une fois par image, **après** `tick`. Si l'outbox contient plus de 512 entrées, le noyau émet un unique événement `sys.overflow` et cesse d'empiler les `event` (les `hostcall` ne sont jamais perdus).
4. Un trap WASM (`RuntimeError` JS) est fatal : le shell recharge l'instance, appelle `boot(cfg, dernierSnapshotValide)` et affiche une notification `error` « redémarrage après plantage ».
5. Le noyau ne fait **aucune** supposition sur l'ordre temporel : `now_ms` peut stagner ou reculer de < 1 s (horloge murale) ; le noyau conserve un `uptime_ms` monotone = `max(uptime_précédent, now_ms − boot_ms)` (définition unique, §5.0.6).
6. **Validation du snapshot** : l'hôte ne valide rien ; il transmet les octets du slot choisi (ou `null`). Le noyau vérifie l'en-tête `WOS1`, le champ `abi` et le `crc32` ; en cas d'échec il repart vide avec `restored: false` et le warning correspondant (`snapshot_checksum_mismatch` ou `snapshot_abi_mismatch`). Aucun slot lisible → l'hôte appelle `boot(cfg, null)` → warning `snapshot_missing`.

**Correspondance des noms de carte** (traçabilité avec les cartes amont/frères) : `on_event(cb)` ≙ `bus_subscribe { sink: "host" }` + consommation des `HostEffect.type = "event"` dans `poll_outbox()` ; `fs::*` ≙ syscalls `0x20`–`0x2B` (`fs_open`…`fs_sync`) ; `send()` ≙ `channel_send` (0x11) ; `spawn` = 0x00.

### 5.3 Hostcalls (noyau → hôte)

Toutes sont asynchrones côté hôte ; le noyau ne bloque jamais l'hôte : il met la tâche en attente de hostcall et la reprend quand `complete_hostcall` arrive (au tick suivant).

| `op` | `args` | `result` (succès) | Erreurs possibles | Émis par |
|---|---|---|---|---|
| `storage.write` | `{ path: string, data_b64: string }` | `{ bytes: number }` | `EIO`, `ENOSPC`, `EQUOTA` | kernel (persistance) |
| `storage.delete` | `{ path: string }` | `{}` | `ENOENT`, `EIO` | kernel |
| `storage.list` | `{ prefix: string }` | `{ entries: [{ path: string, size: number }] }` | `EIO` | kernel / shell |
| `storage.read` | `{ path: string }` | `{ data_b64: string \| null }` | `EIO` | kernel / shell |
| `http.fetch` | `{ url, method, headers: {string:string}, body_b64: string\|null, timeout_ms: number, stream: boolean }` | `{ status: number, headers: {string:string}, body_b64: string }` | `ETIMEDOUT`, `EIO`, `EPROTO` | agent-runtime |
| `log.emit` | `{ level: "debug"\|"info"\|"warn"\|"error", target: string, message: string }` | `{}` | — | tous |

- `"EIO"` pour `http.fetch` couvre : échec réseau, requête bloquée par CORS, réponse non-HTTP. Le message libre doit être **désinfecté** (jamais de clé API ni de header `Authorization` recopié). Les `args.headers` du hostcall (dont `Authorization: Bearer <clé>`, construit par `agent-runtime`) sont **éphémères** : l'hôte ne les écrit jamais dans un log, un événement, une erreur ni un snapshot.
- **Streaming** : si `stream: true`, l'hôte **ne parse rien** : à chaque chunk reçu il appelle `progress_hostcall(call_id, {"chunk_b64": "<octets SSE bruts>"})`, puis termine par `complete_hostcall` avec `{ status, headers, body_b64 }` = corps brut complet. Le parsing SSE (`data:` / `[DONE]`) est fait **exclusivement** par `agent-runtime`. Un provider sans streaming renvoie tout dans `complete_hostcall`.
- **Chemins logiques de persistance (côté ABI, sans préfixe)** : `snapshot` et `meta`. Côté hôte (OPFS/IndexedDB), racine `webos/` : `webos/snapshot.A`, `webos/snapshot.B`, `webos/meta`. Le noyau émet `storage.write { path: "snapshot", data_b64 }` ; l'hôte écrit dans le **slot inactif**, réécrit `webos/meta` en dernier, et répond `{ bytes }` ; le noyau émet alors `fs.synced` (cf. §5.7.5).
- **Quota de concurrence** : l'hôte limite à 8 hostcalls `http.fetch` simultanés ; au-delà il répond `EBUSY` (le noyau réessaie au tick suivant, backoff 250 ms, max 5 tentatives puis `ETIMEDOUT`).

### 5.4 Bus d'événements

- **Topics** : segments `a.b.c` en `[a-z0-9_]` séparés par `.` (≤ 64 octets). **Filtres** : exact ; `*` remplace **exactement un** segment ; `>` en suffixe capture le reste (ex. `fs.changed`, `fs.*`, `agent.>`, `>`).
- **Publication** : `bus_publish { topic, payload }` → `{ seq }` (séquence globale monotone). Le payload doit être un **objet JSON** ≤ 16 Kio. Publication autorisée seulement si l'émetteur possède la capacité correspondant au préfixe : `ui.*` → `ui.control` ; `fs.*`, `task.*`, `sys.*` → réservé au noyau ; `agent.*` → réservé à `agent-runtime`. Violation → `EACCES`.
- **Abonnement** : `bus_subscribe { pattern, sink }` avec `sink ∈ {"host","task"}`. `sink="host"` → chaque événement correspondant est poussé dans l'outbox sous la forme `{type:"event", sub_id, topic, payload, ts_ms}`. `sink="task"` → livré dans la boîte de réception de la tâche appelante sous forme d'enveloppe IPC `kind="event"`.
- **Garanties** : livraison **FIFO, au plus une fois, sans rejeu** (pas de buffer pour les abonnés lents ; les événements sont délivrés au tick suivant la publication). Les événements ne sont **pas persistés** (sauf `agent.audit` qui est écrit dans le VFS, §5.8.4).

| Topic | Payload | Émetteur | Consommateurs attendus |
|---|---|---|---|
| `sys.ready` | `{ abi, version, generation }` | kernel | shell (ferme l'écran de boot) |
| `sys.watchdog` | `{ tick_ms, pid, name }` | kernel | shell (bannière) |
| `sys.panic` | `{ message, last_pid }` | **hôte** (après trap, construit depuis `RuntimeError.message`) | shell (notification, journal) |
| `sys.overflow` | `{ dropped_events }` | kernel | shell |
| `task.spawned` | `{ pid, name, kind, parent }` | kernel | shell (ps), agent |
| `task.exited` | `{ pid, name, code }` | kernel | shell, agent (join) |
| `fs.changed` | `{ path, kind: "created"\|"modified"\|"deleted"\|"renamed", generation, from?: string }` (`from` seulement pour `renamed`) | kernel | shell (explorer), editor, agent |
| `fs.synced` | `{ generation, bytes, duration_ms }` | kernel | shell (indicateur d'enregistrement) |
| `fs.error` | `{ op, path, code, message }` | kernel | shell (notification `warn`) |
| `term.result` | `{ cwd, exit_code, duration_ms }` | kernel (optionnel, après `term_exec` bloquant) | — |
| `agent.session.started` | `{ session, provider, model }` | agent-runtime | shell (drawer) |
| `agent.step` | `{ session, turn }` | agent-runtime | shell |
| `agent.token` | `{ session, delta }` | agent-runtime | shell (streaming) |
| `agent.tool.call` | `{ session, call_id, tool, args }` | agent-runtime | shell (bloc repliable), audit |
| `agent.tool.result` | `{ session, call_id, tool, ok, duration_ms, bytes }` | agent-runtime | shell |
| `agent.confirm.requested` | `{ session, call_id, tool, args, effect }` | agent-runtime | shell (dialogue de confirmation) |
| `agent.audit` | `AuditEntry` (même forme que §5.8.4) | agent-runtime | shell (journal d'audit) |
| `agent.done` | `{ session, reason: "final"\|"max_turns"\|"cancelled"\|"error", turns }` | agent-runtime | shell |
| `agent.error` | `{ session, code, message }` | agent-runtime | shell |
| `ui.notify` | `{ level: "info"\|"warn"\|"error", title, body?: string, source: "agent"\|"shell"\|"app:<id>" }` (`source` ajouté par l'émetteur) | agent-runtime (outil) ou shell | shell (centre de notifications) |
| `ui.open_app` | `{ app: AppId, args?: object }` | agent-runtime (outil) | shell (ouvre/focalise une fenêtre) |

### 5.5 IPC (tâche ↔ tâche)

```rust
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Envelope {
    pub from: Pid,
    pub to: Pid,
    pub kind: String,                  // ≤ 64 octets, ex. "agent.user_message"
    #[serde(default)] pub payload: serde_json::Value,   // objet JSON, ≤ 56 Kio
    #[serde(default)] pub reply_to: Option<u64>,         // corrélation libre
}
```

| Règle | Énoncé |
|---|---|
| Canal | `channel_create { capacity }` : anneau borné `1..=1024` (défaut 16). Créé par une tâche (ou l'hôte). |
| Envoi | `channel_send { ch, msg, block }` : `block=false` → `EAGAIN` si plein ; `block=true` → tâche mise en attente jusqu'à place ou fermeture du canal (`EPIPE`). |
| Réception | `channel_recv { ch, block, timeout_ms }` : `block=false` → `data: null` si vide ; `block=true` avec `timeout_ms` → `ETIMEDOUT` ; canal fermé et vide → `ECANCELED`. |
| Fermeture | `channel_close { ch }` : libère les deux extrémités ; les messages déjà en file restent lisibles, puis `ECANCELED`. |
| Boîte de réception | Chaque tâche reçoit au `spawn` un canal `inbox` (capacité 16) contenant les enveloppes `kind="event"` des abonnements `sink="task"` et `kind="agent.user_message"` (pour une session agent). |
| `kind` réservés | `"event"` (noyau uniquement), `"agent.user_message"` (déposé par `agent_send`, 0x51), `"term.input"`. `"agent.cancel"`, `"agent.confirm_response"`, `"agent.config"` sont réservés v2 : en v1, le shell pilote l'agent uniquement par les syscalls 0x50–0x55. Tout autre `kind` est libre pour les tâches ; préfixer par le nom de la tâche émettrice (`"<task>.<nom>"`). |

### 5.6 Table des syscalls (`syscall(nr, args_json)`)

Colonne **Origine** : `H` = hôte/shell (toutes capacités) ; `T` = tâche (selon capacités) ; `H+T` = les deux. **Tout numéro non listé → `ENOSYS` (8).**

#### Groupe `0x00` — Tâches (processus coopératifs)

| nr | nom | args | `data` retourné | erreurs | Orig. |
|---|---|---|---|---|---|
| `0x00` | `spawn` | `{ kind: string, name: string, args?: object, caps?: Capability[] }` | `{ pid, inbox: ChannelId }` | `EINVAL` (kind inconnu, nom > 32 o), `ENOMEM` (max tâches), `EPERM` (caps) | H+T |
| `0x01` | `exit` | `{ code: i32 }` | `{}` | `EPERM` (hôte) | T |
| `0x02` | `yield` | `{}` | `{}` | `EPERM` (hôte) | T |
| `0x03` | `kill` | `{ pid, signal: "term" \| "kill" }` | `{}` | `ENOENT`, `EPERM` (pid 0/1) | H+T |
| `0x04` | `task_list` | `{}` | `{ tasks: TaskInfo[] }` | — | H+T |
| `0x05` | `task_info` | `{ pid }` | `TaskInfo` | `ENOENT` | H+T |
| `0x06` | `sleep` | `{ ms: number }` | `{}` (bloque la tâche appelante) | `EPERM` (hôte) | T |
| `0x07` | `join` | `{ pid }` | `{ code: i32 }` (bloque jusqu'à `task.exited`) | `ENOENT`, `EPERM` (soi-même) | T |
| `0x0F` | `sys_abi` | `{}` | `{ abi: 1, version: string }` | — | H+T |

```rust
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct TaskInfo {
    pub pid: Pid, pub name: String, pub kind: String, pub state: TaskState,
    pub parent: Option<Pid>, pub caps: Vec<Capability>,
    pub cpu_us: u64,                // estimation = turns × 5 000 (quantum × ticks consommés) ; pas d'horloge interne
    pub turns: u64,                 // nombre de quanta consommés
    pub created_uptime_ms: u64,
    pub exit_code: Option<i32>,
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskState { Ready, Running, Blocked, Zombie }
```

**Registre des `kind` de tâches (v1, figé)** — ajouter un kind = code Rust (pas de plugins dynamiques en v1) :

| `kind` | Caps par défaut | Rôle | Propriétaire |
|---|---|---|---|
| `init` | aucune | Crée l'arborescence VFS au premier boot, publie `sys.ready`, s'arrête | kernel (`Pid 1`) |
| `fs.autosync` | aucune | Coalesce les écritures VFS et soumet `storage.write` (débounce 500 ms, max 1 en vol) | kernel |
| `agent.session` | `fs.read, fs.write, term.exec, ui.control, net.llm` | Session d'agent (`args: { session, provider, … }`) | agent-runtime |
| `demo.counter` | aucune | Tâche de test : incrémente et `yield` ; arg `{ n }` ; sort code 0 après n tours | kernel (tests) |

**Sémantique d'ordonnancement** : file FIFO unique (pas de priorité en v1). Un `tick` sert les tâches `Ready` en round-robin strict, un quantum ≤ 5 ms chacune (ou jusqu'à `yield`/blocage), et **s'arrête dès que le budget de 8 ms est atteint** ; une tâche interrompue reste en tête de file et son compteur `turns` n'est pas incrémenté (elle reprend au tick suivant). `kill("term")` marque `Zombie` au prochain point sûr (sortie de quantum) ; `kill("kill")` libère immédiatement (Fds fermés, canaux fermés, `task.exited {code:-9}`). Un `Zombie` est récolté par `join` ou par le reaper après 1 tick ; `task_list` montre les Zombie jusqu'à récolte.

#### Groupe `0x10` — IPC et bus

| nr | nom | args | `data` | erreurs | Orig. |
|---|---|---|---|---|---|
| `0x10` | `channel_create` | `{ capacity?: number }` | `{ ch }` | `EINVAL` | H+T |
| `0x11` | `channel_send` | `{ ch, msg: Envelope, block?: boolean }` | `{}` | `EBADF`, `EAGAIN`, `EPIPE`, `E2BIG`, `EINVAL` | H+T |
| `0x12` | `channel_recv` | `{ ch, block?: boolean, timeout_ms?: number }` | `{ msg: Envelope \| null }` | `EBADF`, `ETIMEDOUT`, `ECANCELED`, `EPERM` (hôte avec block) | H+T |
| `0x13` | `channel_close` | `{ ch }` | `{}` | `EBADF` | H+T |
| `0x14` | `bus_publish` | `{ topic, payload }` | `{ seq }` | `EINVAL`, `EACCES`, `E2BIG` | H+T |
| `0x15` | `bus_subscribe` | `{ pattern, sink: "host"\|"task" }` | `{ sub }` | `EINVAL` | H+T |
| `0x16` | `bus_unsubscribe` | `{ sub }` | `{}` | `ENOENT` | H+T |

#### Groupe `0x20` — VFS

| nr | nom | args | `data` | erreurs | Orig. |
|---|---|---|---|---|---|
| `0x20` | `fs_open` | `{ path, read?: boolean, write?: boolean, create?: boolean, truncate?: boolean, exclusive?: boolean }` | `{ fd, size }` | `ENOENT`, `EEXIST` (`exclusive` sur fichier existant), `EISDIR`, `EACCES`, `ENOMEM`, `ENAMETOOLONG` | H+T |
| `0x21` | `fs_read` | `{ fd, offset: number, max: number }` (`max` ≤ 65 536) | `{ data_b64, eof: boolean }` | `EBADF`, `EINVAL`, `EACCES` | H+T |
| `0x22` | `fs_write` | `{ fd, data_b64 }` | `{ written: number }` | `EBADF`, `ENOSPC`, `EQUOTA`, `EACCES`, `E2BIG` | H+T |
| `0x23` | `fs_close` | `{ fd }` | `{}` | `EBADF` | H+T |
| `0x24` | `fs_stat` | `{ path }` | `Stat` | `ENOENT`, `ENOTDIR` | H+T |
| `0x25` | `fs_list` | `{ path }` | `{ entries: DirEntry[], truncated: boolean }` (tri par `name` croissant ; ≤ 1 000 entrées puis `truncated: true`) | `ENOENT`, `ENOTDIR` | H+T |
| `0x26` | `fs_mkdir` | `{ path, recursive?: boolean }` | `{ created: number }` | `EEXIST`, `ENOENT`, `ENOTDIR`, `ENAMETOOLONG`, `EACCES` | H+T |
| `0x27` | `fs_rm` | `{ path, recursive?: boolean }` | `{ removed: number }` | `ENOENT`, `EISDIR` (dossier sans `recursive`), `EBUSY` (fichier ouvert), `EPERM` (racine), `EACCES` | H+T |
| `0x28` | `fs_rename` | `{ from, to }` | `{}` | `ENOENT`, `EEXIST`, `EISDIR`, `EINVAL`, `EBUSY` (fichier ouvert en écriture), `EACCES` | H+T |
| `0x29` | `fs_watch` | `{ prefix }` | `{ sub }` | `EINVAL` | H+T |
| `0x2A` | `fs_unwatch` | `{ sub }` | `{}` | `ENOENT` | H+T |
| `0x2B` | `fs_sync` | `{}` | `{ generation }` (planifie un `storage.write` immédiat, non bloquant) | — | H+T |

> `fs_watch` est un sucre : `bus_subscribe { pattern: "fs.changed", sink }` filtré sur `prefix`. Un seul canal de livraison par abonnement ; `SubId` est partagé avec le bus (`fs_unwatch` = `bus_unsubscribe`).

```rust
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Stat { pub path: String, pub kind: NodeKind, pub size: u64,
    pub created_ms: u64, pub modified_ms: u64, pub generation: u64, pub mode: u16 }
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind { File, Dir }
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct DirEntry { pub name: String, pub path: String, pub kind: NodeKind, pub size: u64 }
```

#### Groupe `0x40` — Système

| nr | nom | args | `data` | erreurs | Orig. |
|---|---|---|---|---|---|
| `0x40` | `sys_uptime` | `{}` | `{ uptime_ms, wall_ms, generation }` | — | H+T |
| `0x41` | `sys_stats` | `{}` | `{ tasks, fds, channels, mem_bytes, vfs_bytes, vfs_files, tick_p95_us, dirty: boolean, last_sync_generation }` | — | H+T |
| `0x42` | `sys_log` | `{ level: "debug"\|"info"\|"warn"\|"error", target, message }` (message ≤ 1 Kio) | `{}` | `E2BIG` | H+T |
| `0x43` | `sys_random` | `{ len }` (`1..=64`) | `{ data_b64 }` (PRNG ensemencé au boot) | `EINVAL` | H+T |

#### Groupe `0x50` — Session d'agent (pilotage par le shell)

| nr | nom | args | `data` | erreurs | Orig. |
|---|---|---|---|---|---|
| `0x50` | `agent_configure` | `{ session, provider: "mock"\|"openai_compat", base_url?, model?, api_key?, auto_approve?: EffectClass[], limits?: { max_turns?, max_tool_calls?, max_context_tokens?, max_output_tokens?, timeout_llm_ms?, timeout_tool_ms?, max_consecutive_errors? } }` | `{ ok: true, pid }` | `EINVAL`, `ENOTSUP`, `EPERM`, `ENOMEM`, `EQUOTA` | H |
| `0x51` | `agent_send` | `{ session, text }` (text ≤ 8 Kio) | `{ accepted: true }` | `ENOENT`, `EAGAIN` (un tour est déjà en cours), `E2BIG` | H |
| `0x52` | `agent_cancel` | `{ session }` | `{}` | `ENOENT` | H |
| `0x53` | `agent_confirm` | `{ call_id: number, approved: boolean }` | `{}` | `ENOENT` (appel inconnu/expiré) | H |
| `0x54` | `agent_state` | `{ session }` | `{ state: "idle"\|"thinking"\|"tool_pending"\|"awaiting_confirm"\|"running_tool", turn, pending?: { call_id, tool, args, effect } }` | `ENOENT` | H |
| `0x55` | `agent_audit` | `{ limit?: number, since_seq?: number }` | `{ entries: AuditEntry[] }` (les 50 dernières par défaut) | `EINVAL` | H+T |

- `api_key` n'est **jamais** écrit dans le VFS ni dans le snapshot : il vit dans la mémoire de l'agent-runtime et repart à zéro au rechargement. Le shell le garde dans `localStorage` (§7 R-09) et le repasse à chaque boot via `agent_configure`.
- `session` : `[a-z0-9_]{1,32}`. **v1 n'accepte que `"main"`** ; toute autre valeur → `ENOTSUP` (20) (le modèle par id reste prêt pour v2). La première `agent_configure` crée la session et spawne une tâche `agent.session` (caps par défaut) ; `ENOMEM` si max tâches atteint. `EAGAIN` de `agent_send` quand `state != "idle"`.
- `agent_send` dépose une enveloppe `kind:"agent.user_message"` dans l'inbox de la tâche `agent.session` (blocage si l'inbox est pleine, jamais de perte silencieuse).
- `auto_approve` : valeurs admises = `"mutating"`, `"network"`, `"ui_control"` (valeurs JSON de `EffectClass`, §5.1) ; toute autre valeur → `EINVAL`. La liste ne vit que dans la session (non persistée).

#### Groupe `0x60` — CLI / terminal

| nr | nom | args | `data` | erreurs | Orig. |
|---|---|---|---|---|---|
| `0x60` | `term_exec` | `{ line, cwd }` (`line` ≤ 4 Kio) | `{ stdout, stderr, exit_code, cwd }` | `EINVAL`, `ENOENT` (cwd), `EACCES`, `E2BIG` | H+T |

- `term_exec` est **synchrone** du point de vue de l'hôte (il exécute la ligne et rend la main). Les commandes bloquantes sont interdites (`kill` d'un pid valide est autorisé, retour immédiat). Sortie tronquée à **16 Kio** par flux (`stdout`+`stderr`), avec suffixe `…[tronqué]`.
- **Grammaire v1** : `commande [args…]` séparés par des espaces, pas de quotes complexes (une paire `"…"` acceptée), pas de pipes, pas de `;`, pas de redirection sauf `>` et `>>` pour `echo`. Chemin relatif résolu depuis `cwd` ; `cd` sans argument → `/home/user`.
- **Commandes v1** (must) : `help`, `ls [path]` (`-l` optionnel), `cd <path>`, `pwd`, `cat <file>`, `echo <texte> [> file | >> file]`, `mkdir [-p] <path>`, `touch <file>`, `rm [-r] <path>`, `ps`, `kill <pid>`, `uptime`, `df`, `tree [path]` (profondeur ≤ 3). `clear` est géré par le shell (côté client).
- **Codes de sortie** : `0` succès ; `1` erreur d'usage/argument ; `2` introuvable (`ENOENT`) ; `3` refusé (`EACCES`/`EPERM`). `stderr` porte un préfixe `erreur: <nomErrno>: `.
- **Erreurs** : `term_exec` ne renvoie `ok:false` que si l'appelant n'a pas la capacité `term.exec` (`EACCES`), si `cwd` n'existe pas (`ENOENT`) ou si `line` dépasse 4 Kio (`E2BIG`). Toute erreur d'une commande (capacité sur `mkdir`/`rm`, `ENOENT`, usage) est rendue **dans `data`** : `ok:true`, `exit_code` ∈ {1,2,3}, `stderr` préfixé `erreur: <NomErrno>: `.
- `term_exec` s'exécute avec les capacités de l'appelant (hôte : toutes ; tâche `agent.session` : `fs.read`, `fs.write`, `term.exec` → pour l'agent, `mkdir`/`rm` et la redirection hors `/home/user` échouent avec `exit_code = 3` et `stderr` commençant par `erreur: EACCES: `).

### 5.7 VFS — sémantique, chemins, persistance

#### 5.7.1 Chemins
- Chemin **absolu** obligatoire (`/`), composants séparés par `/`. Longueur ≤ **256 octets** UTF-8 ; composant ≤ **64 octets** ; profondeur ≤ **16** ; caractères interdits : `/`, `\0`. `ENAMETOOLONG` au dépassement.
- **Normalisation** (avant toute résolution) : suppression des `.` ; résolution des `..` ; un `..` qui franchit la racine → **`EINVAL`** (jamais d'évasion silencieuse). Fin de normalisation : `/` seul, ou sans `/` final.
- Un chemin relatif passé à un syscall VFS → `EINVAL` (seul `term_exec` résout depuis `cwd`).

#### 5.7.2 Arborescence initiale (créée par `init` au premier boot)

```
/                      (dir, non supprimable)
├── home/
│   └── user/          (dir, cwd par défaut du terminal ; README.md pré-écrit)
├── system/            (dir, écriture réservée à l'hôte ; ACCÈS tache → EACCES)
│   └── ui/            (session.json, settings.json)
├── var/
│   └── log/
│       └── agent/     (audit.jsonl)
└── tmp/               (dir, non persistant : vidé au boot)
```

- `mode` : `0o644` fichiers, `0o755` dossiers. **Pas d'utilisateurs ni de propriétaires** en v1 : l'enforcement se fait par capacité (`fs.*`) + règle « écriture `/system` réservée à l'hôte ».
- **`init` n'incrémente pas `generation`** : les dossiers créés par `init` au premier boot ne sont pas comptés et n'émettent pas `fs.changed` ; `generation` vaut **0** après un boot initial ou après restauration d'un snapshot à `generation: 0` (la première mutation d'un fichier produit `generation: 1`).
- **`/var/log/agent`** : nœud protégé — seul le canal d'audit interne du noyau (utilisé par `agent-runtime`) y écrit par append, jamais via `fs_write` ; toute écriture/suppression/renommage via `fs_open`/`fs_write`/`fs_rm`/`fs_rename` (outils, `term_exec`, shell) renvoie `EACCES` ; la suppression du dossier ou du fichier est refusée même à l'hôte (`EPERM`).

#### 5.7.3 Sémantique des opérations
- `fs_open` : `read=true` exige `fs.read`, `write=true` exige `fs.write`. `create` + `truncate` sont explicites (pas de mode « w » implicite). `open` sur dossier → `EISDIR`. `exclusive:true` + fichier existant → `EEXIST`. Un `Fd` appartient à son créateur ; l'hôte a ses propres `Fd`.
- **Création** : `fs_open {create:true}` sur un chemin absent crée un fichier vide, **incrémente `generation`** et émet `fs.changed {kind:"created"}` (au tick suivant) ; sur un fichier existant avec `create:true` sans `exclusive` : ouvre, sans événement ni génération.
- `fs_write` : **pas de curseur par `Fd` en v1** — `fs_write` ajoute toujours à la taille courante ; la lecture positionnée se fait par l'`offset` explicite de `fs_read` (aucun `lseek`). Toute écriture **marque le fichier `modified`**, incrémente `generation` (une génération par opération mutante réussie) et émet `fs.changed` (au tick suivant). **Atomique** : en cas de `EQUOTA`/`ENOSPC`/`E2BIG`, rien n'est écrit et la taille est inchangée. Un `Fd` ouvert en écriture bloque `fs_rm` et `fs_rename` sur ce fichier (`EBUSY`).
- `fs_stat` : `created_ms` = `wall_ms` à la création du nœud ; `modified_ms` = `wall_ms` de la dernière mutation ; `generation` = génération de la dernière mutation du nœud.
- `fs_rm` : récursif ⇒ émet un `fs.changed {kind:"deleted"}` par nœud supprimé (ordre : enfants avant parent) ; `/` → `EPERM`.
- `fs_rename` : pas d'écrasement (destination existante → `EEXIST`) ; émet `fs.changed {kind:"renamed", path: to, from: from}`.
- **Quotas** : total VFS ≤ `limits.max_vfs_bytes` (8 Mio) → `EQUOTA` ; fichier ≤ `limits.max_file_bytes` (512 Kio) → `EQUOTA` pour l'écriture qui dépasserait ; `max_tasks` 64 ; `max_fds` 256 (global) → `ENOMEM`.

#### 5.7.4 Watchers
`fs_watch { prefix }` filtre `fs.changed` par préfixe de chemin. Pour un abonnement `sink="host"`, l'événement arrive dans l'outbox avec `sub_id`. Pour un abonnement `sink="task"`, il arrive dans la boîte de réception de la tâche.

#### 5.7.5 Persistance (OPFS prioritaire, IndexedDB en repli)

- **Write-behind** : une mutation rend le VFS `dirty`. La tâche `fs.autosync` planifie un `storage.write` **500 ms après la dernière mutation** (au plus un en vol ; les mutations suivantes coalescent). `fs_sync` planifie immédiatement. `pagehide`/`visibilitychange` déclenche un `fs_sync` côté shell.
- **Snapshot** (retourné par `snapshot()` / passé à `boot()`) : contenu **binaire** = en-tête ASCII `WOS1` (4 o) + `u32` little-endian `abi` + charge JSON UTF-8 :
  ```json
  { "generation": 42,
    "nodes": { "/home/user/notes.md": { "kind": "file", "mode": 420, "created_ms": 1798490000000, "modified_ms": 1798490001000, "data_b64": "IyBub3Rlcwo=" } },
    "dirs": ["/", "/home", "/home/user", "/system", "/system/ui", "/var", "/var/log", "/var/log/agent", "/tmp"],
    "crc32": "1a2b3c4d" }
  ```
  `crc32` = CRC32 de la charge JSON (sans la clé). Les fichiers sous `/tmp` ne sont **pas** inclus. Taille maximale ≤ 12 Mio (VFS plafonné à 8 Mio, base64 inclus).
- **Deux slots + pointeur** : le noyau émet `storage.write { path: "snapshot", data_b64 }` (chemin logique, sans préfixe, §5.3). L'hôte (JS) écrit dans le **slot inactif**, réécrit le pointeur **en dernier**, et répond `{ bytes }` ; le noyau émet alors `fs.synced { generation, bytes, duration_ms }`. Côté OPFS (racine `webos/`) : `webos/snapshot.A`, `webos/snapshot.B`, `webos/meta`. Les noms de slot `A`/`B` ne sont connus que de l'hôte ; le noyau ne les voit jamais. Contenu de `webos/meta` :
  ```json
  { "version": 1, "active": "A", "generation": 42, "bytes": 81234, "crc32": "1a2b3c4d", "written_at_ms": 1798490002000 }
  ```
- **Au boot, qui valide quoi** : l'hôte lit `webos/meta`, choisit le slot `active` et transmet ses octets bruts à `boot(cfg, snapshot)` (aucune validation côté hôte ; si `webos/meta` est illisible, il essaie l'autre slot, puis `boot(cfg, null)`). Le noyau valide en-tête `WOS1`, `abi` et `crc32` (§5.2 règle 6) et renvoie `restored` + `warnings` (`snapshot_checksum_mismatch`, `snapshot_abi_mismatch`, `snapshot_missing`).
- **Repli** : la détection porte sur `'createWritable' in FileSystemFileHandle.prototype` (pas sur la seule présence de `getDirectory`). Si `getDirectory` est absent, ou si `createWritable` est absent (Safari < 26 selon la relève du 2026-12-28, à revérifier §12), l'hôte utilise en cascade : (1) un `Worker` dédié avec `createSyncAccessHandle` si disponible, (2) IndexedDB (clés logiques `webos/snapshot.A`, `webos/snapshot.B`, `webos/meta` ; blobs `ArrayBuffer`), (3) mémoire seule + bannière `warn` « persistance indisponible ».
- **Verrou mono-onglet** : avant le boot, l'hôte demande `navigator.locks.request("webos-writer", {ifAvailable:true})`. Verrou refusé ⇒ boot en **lecture seule** (`warnings:["read_only_other_tab"]`), bannière, aucune écriture de snapshot ni de VFS (toute mutation → `EBUSY`).

### 5.8 API outils des agents (`crates/agent-runtime`)

```rust
pub trait Tool: Send {
    fn name(&self) -> &'static str;                 // "fs.read", …
    fn description(&self) -> &'static str;
    fn schema(&self) -> serde_json::Value;          // JSON Schema (sous-ensemble §5.9.1)
    fn effect(&self) -> EffectClass;
    fn call(&self, ctx: &mut ToolCtx, args: serde_json::Value) -> ToolResult;
}
pub struct ToolResult {
    pub ok: bool,
    pub content: String,               // texte pour le LLM (≤ 64 Kio, tronqué avec marqueur)
    pub error: Option<ToolError>,      // { code: String, message: String }
    pub output_truncated: bool,
    pub audit: serde_json::Value,      // résumé non sensible pour le journal (§5.8.4)
}
```

#### 5.8.1 Les 7 outils de la v1 (noms et schémas NORMATIFS)

| Outil | Effet | Capacité exigée | Confirmation | Implémentation |
|---|---|---|---|---|
| `fs.read` | `ReadOnly` | `fs.read` | non | `fs_open`+`fs_read` boucle |
| `fs.write` | `Mutating` | `fs.write` | **oui** | `fs_open` (+ `exclusive` si `mode:"create"`) + `fs_write` + `fs_close` |
| `fs.list` | `ReadOnly` | `fs.read` | non | `fs_list` par niveau, BFS sur `depth` niveaux, agrégation dans l'outil |
| `term.exec` | `Mutating` | `fs.read`,`fs.write`,`term.exec` | **oui** | `term_exec` |
| `ui.notify` | `UiControl` | `ui.control` | non (limité 5/min) | `bus_publish "ui.notify"` |
| `ui.open_app` | `UiControl` | `ui.control` | non | `bus_publish "ui.open_app"` |
| `sys.uptime` | `ReadOnly` | — | non | `sys_uptime` |

**Schémas (arguments) — `additionalProperties: false` partout.**

```json
// fs.read
{"type":"object","additionalProperties":false,
 "required":["path"],
 "properties":{"path":{"type":"string","maxLength":256,"description":"Chemin absolu, ex. /home/user/notes.md"}}}
// → { ok, content: string, bytes: number, truncated: boolean }   (contenu max 64 Kio ; au-delà tronqué + truncated=true)

// fs.write
{"type":"object","additionalProperties":false,
 "required":["path","content"],
 "properties":{"path":{"type":"string","maxLength":256},
               "content":{"type":"string","maxLength":65536},
               "mode":{"type":"string","enum":["overwrite","create","append"],"default":"overwrite"}}}
// → { ok, path: string, bytes_written: number, created: boolean }
// mode "create" → EEXIST si le fichier existe (implémenté via fs_open {create:true, exclusive:true}) ; "overwrite" crée si absent ; "append" ajoute.

// fs.list
{"type":"object","additionalProperties":false,
 "required":["path"],
 "properties":{"path":{"type":"string","maxLength":256},
               "depth":{"type":"integer","minimum":1,"maximum":3,"default":1}}}
// → { ok, entries: [{ name, path, kind: "file"|"dir", size }], count: number, truncated: boolean }   (≤ 500 entrées cumulées, BFS par profondeur)

// term.exec
{"type":"object","additionalProperties":false,
 "required":["command"],
 "properties":{"command":{"type":"string","minLength":1,"maxLength":4096},
               "cwd":{"type":"string","maxLength":256,"default":"/home/user"}}}
// → { ok, stdout: string, stderr: string, exit_code: number, cwd: string }   (stdout+stderr ≤ 16 Kio chacun)

// ui.notify
{"type":"object","additionalProperties":false,
 "required":["level","title"],
 "properties":{"level":{"type":"string","enum":["info","warn","error"]},
               "title":{"type":"string","maxLength":80},
               "body":{"type":"string","maxLength":400}}}
// → { ok, delivered: true }

// ui.open_app
{"type":"object","additionalProperties":false,
 "required":["app"],
 "properties":{"app":{"type":"string","enum":["terminal","files","editor","calc","settings","assistant"]},
               "args":{"type":"object","maxProperties":0,"description":"Réservé v2 — doit être {} en v1"}}}
// → { ok, opened: true }

// sys.uptime
{"type":"object","additionalProperties":false,"properties":{}}
// → { ok, uptime_ms: number, wall_ms: number, generation: number }
```

#### 5.8.2 Erreurs d'outil (chaînes stables)

| `code` | Sens | Repli LLM |
|---|---|---|
| `TOOL_NOT_FOUND` | nom d'outil inconnu | message d'erreur → le modèle réessaie |
| `TOOL_BAD_ARGS` | échec de validation JSON Schema (message = champ fautif) | idem |
| `TOOL_DENIED` | l'utilisateur a refusé la confirmation | le modèle doit cesser cette action |
| `TOOL_TIMEOUT` | > 2 000 ms d'horloge murale entre le tick d'entrée et le tick de sortie de l'outil | idem |
| `TOOL_FAILED` | erreur du noyau : `{ "code": "EPERM"\|"ENOENT"\|…, "message": … }` | selon errno |
| `TOOL_CANCELLED` | session annulée pendant l'exécution | fin de tour |

#### 5.8.3 Politique de confirmation

- Classe d'effet `ReadOnly` → exécution **immédiate**, pas de confirmation.
- Classe `UiControl` → immédiate, **débit limité** : max 5 `ui.notify`/min et 3 `ui.open_app`/min par session ; au-delà → `TOOL_DENIED` (`rate_limited`).
- Classes `Mutating` et `Network` → **confirmation humaine obligatoire** sauf si la classe figure dans `auto_approve` de `agent_configure` (choix explicite de l'utilisateur, **non persistant** : re-saisi à chaque session, jamais relu depuis `settings.json`).
  - Flux : l'agent publie `agent.confirm.requested { session, call_id, tool, args, effect }`, passe en `awaiting_confirm` et attend `agent_confirm { call_id, approved }` (timeout **120 s** → refus automatique `TOOL_DENIED`, `timeout`).
  - L'UI affiche : nom de l'outil, classe d'effet, **aperçu** (pour `fs.write` : chemin, `created`/`overwrite`/`append`, ≤ 512 premiers caractères du contenu, nb d'octets ; pour `term.exec` : la ligne exacte et le `cwd`), boutons `Refuser` (défaut clavier) / `Autoriser`.
  - Une confirmation autorise **un seul appel** (jamais une classe entière).
- `fs.write` vers `/system/**` → `TOOL_FAILED EACCES` même si confirmé.
- `term.exec` de l'agent : `mkdir`, `rm` et la redirection `>` hors `/home/user` échouent avec `exit_code = 3` et `stderr` commençant par `erreur: EACCES: ` (capacité `fs.admin` absente ; le résultat de l'outil a `ok:true`, `content` porte stdout/stderr).

#### 5.8.4 Journal d'audit (`AuditEntry`, écrit dans `/var/log/agent/audit.jsonl` + événement `agent.audit`)

```json
{ "seq": 7, "ts_ms": 1798490005000, "session": "main", "turn": 2,
  "tool": "fs.write", "args_digest": "sha256:9f2c…", "effect": "mutating",
  "decision": "confirmed", "ok": true, "duration_ms": 4, "error": null,
  "summary": { "path": "/home/user/notes.md", "bytes": 412 } }
```
- `decision` ∈ `auto` (ReadOnly/auto_approve), `confirmed`, `denied`, `timeout`, `error`.
- `args_digest` = SHA-256 hexadécimal du JSON canonique des arguments (tri des clés, sans espaces). **Les valeurs des arguments ne sont pas stockées** ; `summary` ne contient que des champs whitelistés par outil (`path`, `bytes`, `app`, `exit_code`, `command[:80]`).
- Rétention : 500 entrées max (rotation : réécriture des 250 dernières) ; `agent_audit { limit, since_seq }` sert la vue UI.
- **Intégrité** : l'écriture passe par le canal d'audit interne du noyau (append), jamais par `fs_write` ; `/var/log/agent` est protégé (§5.7.2) — ni l'agent, ni `term.exec`, ni le shell ne peuvent réécrire ou supprimer le journal.

### 5.9 Contrat agent-runtime

```rust
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct LlmRequest { pub model: String, pub messages: Vec<ChatMessage>, pub tools: Vec<ToolSpec>,
                        pub max_tokens: u32, pub stream: bool }

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum ChatMessage {
    System { content: String },
    User { content: String },
    Assistant { content: Option<String>, tool_calls: Vec<ToolCall> },
    Tool { call_id: String, name: String, content: String },
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct ToolCall { pub id: String, pub name: String, pub args_json: String }
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct ToolSpec { pub name: String, pub description: String, pub parameters: serde_json::Value }
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct Usage { pub prompt_tokens: u32, pub completion_tokens: u32 }

#[derive(Debug, Clone)]
pub enum LlmEvent { Delta(String), ToolCalls(Vec<ToolCall>), Done { usage: Usage },
                    Error { code: LlmErrorCode, message: String } }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmErrorCode { Transport, HttpStatus, RateLimited, BadResponse, Timeout, Cancelled, NotConfigured }

pub trait LlmProvider {
    fn id(&self) -> &'static str;                       // "mock" | "openai_compat"
    fn complete(&mut self, host: &mut dyn Host, req: &LlmRequest,
                on_event: &mut dyn FnMut(LlmEvent)) -> Result<(), LlmErrorCode>;
}
```

Mapping `LlmErrorCode` → `agent.error.code` (chaînes stables) :

| Variante Rust | `agent.error.code` |
|---|---|
| `Transport` | `LLM_TRANSPORT` |
| `HttpStatus` | `LLM_HTTP_<status>` (ex. `LLM_HTTP_401`) |
| `RateLimited` | `LLM_RATE_LIMITED` |
| `BadResponse` | `LLM_BAD_RESPONSE` |
| `Timeout` | `LLM_TIMEOUT` |
| `Cancelled` | `LLM_CANCELLED` |
| `NotConfigured` | `LLM_NOT_CONFIGURED` |
| hostcall `http.fetch` en `EIO` vers l'origine LLM | `LLM_CORS` |
| 2 échecs de validation d'arguments d'outil | `BAD_TOOL_CALL` |

- **Boucle d'agent** (`agent.session`), états : `Idle → Thinking → (ToolPending → AwaitingConfirm → RunningTool → Thinking)* → Idle` (valeurs JSON exposées par `agent_state` : `idle`, `thinking`, `tool_pending`, `awaiting_confirm`, `running_tool`). `agent.done.reason` ∈ `final` (le modèle répond sans outil), `max_turns`, `cancelled`, `error`.
- **Budget par défaut** (surchargeable via `agent_configure.limits`, §5.6 0x50) : `max_turns = 12`, `max_tool_calls = 24` par tour utilisateur, `max_context_tokens = 32 000` (estimation = caractères / 4), `max_output_tokens = 2 048`, `timeout_llm_ms = 30 000`, `timeout_tool_ms = 2 000`, `max_consecutive_errors = 3`.
- **Troncature du contexte** : si l'estimation dépasse `max_context_tokens`, supprimer d'abord les messages `Tool` les plus anciens (en remplaçant leur contenu par `"[sortie tronquée]"`), puis les paires assistant/tool les plus anciennes ; **jamais** le message `System` ni le dernier message `User`.
- **Récupération d'erreur** : sortie violant le sous-ensemble JSON Schema (§5.9.1) → renvoyer le message d'erreur au modèle dans un message `Tool` (`TOOL_BAD_ARGS`), 1 nouvelle tentative ; 2 échecs consécutifs → `agent.error { code: "BAD_TOOL_CALL" }` et arrêt. Réponse HTTP non-200 → `agent.error { code: "LLM_HTTP_<status>" }` (pas de retry automatique hors `429` : 1 retry après 2 s).
- **Mock provider** (obligatoire, zéro réseau) : script déterministe — sur le tour 1, si le texte utilisateur contient « crée » + un nom de fichier `.md` (regex `([\w./-]+\.md)`), émet un `ToolCalls` `fs.write { path: "/home/user/<nom>", content: <texte contenu dans la demande> }` ; sinon répond un texte fixe. Sur le tour suivant, répond `final` avec le résumé des résultats d'outils. Il est la **seule** dépendance des tests CI et de la démo hors-ligne.
- **OpenAI-compatible provider** : `POST {base_url}/chat/completions`, en-têtes `Authorization: Bearer <api_key>`, `Content-Type: application/json`, `stream: true` (SSE). La requête HTTP réelle est exécutée par l'hôte (`http.fetch`, §5.3) — `agent-runtime` ne fabrique que le JSON et parse les deltas/fin de flux.

#### 5.9.1 Sous-ensemble JSON Schema validé par le runtime (v1)
`type` (`object`,`string`,`integer`,`boolean`,`array`), `required`, `properties`, `additionalProperties:false`, `enum`, `minLength`, `maxLength`, `minimum`, `maximum`, `items`, `maxProperties`. Tout autre mot-clé **est ignoré**. (Pas de dépendance à un crate `jsonschema` lourd.)

### 5.10 Contrat shell (`apps/shell`, TypeScript)

#### 5.10.1 Interface `AppContext` — ce que le shell fournit à chaque application intégrée

```ts
export type AppId = "terminal" | "files" | "editor" | "calc" | "settings" | "assistant";

export interface AppContext {
  appId: AppId;
  windowId: string;                      // "w_<n>" — stable pendant la session
  args: Record<string, unknown>;         // ex. { path: "/home/user/notes.md" }
  fs: {
    readText(path: string): Promise<string>;           // open+read+close, UTF-8
    readBytes(path: string): Promise<Uint8Array>;
    writeText(path: string, text: string): Promise<void>;   // open(create,truncate)+write+close
    list(path: string): Promise<DirEntry[]>;
    stat(path: string): Promise<Stat>;
    mkdir(path: string, recursive?: boolean): Promise<void>;
    rm(path: string, recursive?: boolean): Promise<void>;
    watch(prefix: string, cb: (ev: FsChanged) => void): () => void;
  };
  term: { exec(line: string, cwd: string): TermResult };       // wrapper de 0x60 (synchrone)
  agent: {
    configure(cfg: AgentConfig): { pid: number };     // wrapper 0x50
    send(session: string, text: string): void;        // wrapper 0x51
    cancel(session: string): void;                    // wrapper 0x52
    confirm(callId: number, approved: boolean): void; // wrapper 0x53 — réservé au dialogue modal du shell (couche hôte)
    state(session: string): AgentState;               // wrapper 0x54
    on<K extends AgentEventTopic>(topic: K, cb: (payload: AgentEventMap[K]) => void): () => void;
  };
  ui: {
    notify(n: { level: "info" | "warn" | "error"; title: string; body?: string }): void;  // passe par le bus (ui.notify), jamais par un raccourci interne
    setTitle(t: string): void;
    close(): void;
  };
  theme: { tokens: Record<string, string>; mode: "dark" | "light" };
}

export interface AppDefinition {
  id: AppId;
  title: string; icon: string;                     // nom de token d'icône du design system
  singleton: boolean;                              // true → focus si déjà ouverte
  presentation: "window" | "drawer";               // "assistant" est un drawer
  defaultSize: { w: number; h: number }; minSize: { w: number; h: number };
  mount(root: HTMLElement, ctx: AppContext): () => void;   // retourne unmount()
}

// ---- Types référencés par AppContext (miroir exact des payloads JSON §5.4 / §5.6) ----
export type EffectClassJson = "read_only" | "mutating" | "network" | "ui_control";
export interface AgentLimits { max_turns: number; max_tool_calls: number; max_context_tokens: number;
  max_output_tokens: number; timeout_llm_ms: number; timeout_tool_ms: number; max_consecutive_errors: number; }
export interface AgentConfig {
  session: string; provider: "mock" | "openai_compat";
  base_url?: string; model?: string; api_key?: string;
  auto_approve?: EffectClassJson[]; limits?: Partial<AgentLimits>;
}
export type AgentRunState = "idle" | "thinking" | "tool_pending" | "awaiting_confirm" | "running_tool";
export interface AgentState { state: AgentRunState; turn: number;
  pending?: { call_id: number; tool: string; args: unknown; effect: EffectClassJson } }
export type AgentEventTopic = "agent.session.started" | "agent.step" | "agent.token" | "agent.tool.call"
  | "agent.tool.result" | "agent.confirm.requested" | "agent.audit" | "agent.done" | "agent.error";
export type AgentEventMap = Record<AgentEventTopic, unknown>;   // payloads : §5.4
export interface FsChanged { path: string; kind: "created" | "modified" | "deleted" | "renamed";
  generation: number; from?: string }
export interface TermResult { stdout: string; stderr: string; exit_code: number; cwd: string }
export interface DirEntry { name: string; path: string; kind: "file" | "dir"; size: number }
export interface Stat { path: string; kind: "file" | "dir"; size: number; created_ms: number;
  modified_ms: number; generation: number; mode: number }
```

- **Confirmation (F-16)** : le dialogue modal est rendu par la couche `shell/` (au-dessus des apps), déclenché par l'événement `agent.confirm.requested` ; c'est elle seule qui appelle `agent.confirm` (syscall 0x53). Aucune app ne peut approuver un appel ; l'app `assistant` écoute `agent.>` et affiche.
- **Règle d'or** : une app ne parle **jamais** au WASM directement, ne connaît pas l'ABI L0, et ne stocke rien en `localStorage`. Toutes les données passent par `ctx.fs` / `ctx.term` / `ctx.agent` / le bus.
- **Règle de sécurité UI** : toute sortie d'agent ou de fichier rendue dans le DOM passe par `textContent` (jamais `innerHTML` avec des données).
- **Cycle de vie** : `mount()` est appelé au `ui.open_app`/lancement, `unmount()` à la fermeture. Fermer une fenêtre d'une app `singleton` démonte l'app ; la rouvrir monte une instance neuve.

#### 5.10.2 Événements consommés par le shell (abonnements `sink="host"` obligatoires)

| Pattern abonné | Effet attendu dans le shell |
|---|---|
| `sys.>` | `sys.ready` ferme l'écran de boot ; `sys.watchdog`/`sys.panic`/`sys.overflow` → notification `warn`/`error` |
| `fs.changed` | rafraîchit l'explorateur, l'onglet actif de l'éditeur (indicateur « modifié à l'extérieur »), l'indicateur d'enregistrement |
| `fs.synced`, `fs.error` | indicateur d'état de sauvegarde (idle/syncing/error) |
| `task.>` | liste `ps` du terminal, compteur de tâches de la barre d'état |
| `agent.>` | drawer assistant : fil de conversation (`agent.token` en streaming), blocs d'outils repliables, `agent.confirm.requested` → **dialogue modal** (refus = défaut clavier), `agent.audit` → journal, `agent.done`/`agent.error` → état |
| `ui.notify` | centre de notifications + toast |
| `ui.open_app` | ouvre/focalise l'app demandée, avec `args` |

#### 5.10.3 Fichiers de session UI (VFS, chemin et schéma NORMATIFS)

```json
// /system/ui/session.json — écrit par le shell (hôte) à chaque changement structurel (débounce 300 ms)
{ "version": 1, "theme": "dark",
  "windows": [ { "id": "w_01", "app": "terminal", "title": "Terminal",
                 "x": 64, "y": 64, "w": 720, "h": 420,
                 "state": "normal", "z": 1 } ],
  "focused": "w_01",
  "drawer": { "open": false, "session": "main" } }

// /system/ui/settings.json — réglages persistants
{ "version": 1, "theme": "dark",
  "agent": { "provider": "mock", "model": null, "base_url": null },
  "notifications": { "enabled": true },
  "ui": { "animations": true } }
```
- Au boot : le shell lit `settings.json` puis `session.json` ; pour chaque fenêtre, il vérifie que l'app existe, borne `x,y,w,h` à la taille du viewport, et **relance** `mount()` (l'état interne d'une app n'est pas restauré en v1, sauf le fichier ouvert dans l'éditeur via `args`).
- `api_key` n'est **jamais** dans ces fichiers : clé `webos.llm_key.<provider>` de `localStorage`, lue au démarrage puis passée à `agent_configure`.
- `auto_approve` n'est **pas** persisté : le champ est ignoré au boot s'il est présent dans un fichier existant ; seul `agent_configure` (session courante) le porte (§5.8.3).

### 5.11 Propriété des contrats et procédure de changement

| Contrat | Propriétaire (carte) | Consommateurs | Changement |
|---|---|---|---|
| §5.0–5.7 (sys-api, ABI L0, syscalls, VFS, CLI) | `t_4bb3ee21` | `t_63780a2f`, `t_0418cf73`, `t_2de3e85b` | Additif → PR + §13 ; breaking → ADR + `ABI_VERSION = 2` + fixtures |
| §5.8–5.9 (outils, audit, agent-runtime) | `t_0418cf73` | `t_63780a2f`, `t_2de3e85b` | idem |
| §5.10 (shell, AppContext, session.json) | `t_63780a2f` | `t_0418cf73` (drawer), `t_2de3e85b` | idem |
| `docs/contracts/abi-v1.json` + `fixtures/` | `t_4bb3ee21` | tous | Un fixture = un cas de test partagé Rust↔TS |

**Procédure** (non négociable) : (1) constater l'écart par commentaire sur `t_793e468b` ; (2) si additif, mettre à jour ce §5 + `abi-v1.json` + fixture dans le même changement ; (3) si breaking, ouvrir un ADR au §10 et bumper `ABI_VERSION` ; (4) jamais deux implémenteurs ne « corrigent » un contrat chacun de leur côté.

---

## 6. Périmètre MVP v0.1 (daté, chiffré)

### 6.1 DANS le périmètre (features avec critères falsifiables)

Priorité : **P0** = sans elle le MVP n'existe pas ; **P1** = doit être livrée pour la démo ; **P2** = coupable en dernier recours.

| ID | Fonction | Prio | Critère d'acceptation vérifiable | Carte |
|---|---|---|---|---|
| F-01 | Boot, écran de boot, bureau vide, dock, horloge | P0 | après `boot()`, `sys.ready` reçu ≤ 300 ms (hors téléchargement du WASM) ; écran de boot masqué ; horloge locale correcte | t_63780a2f |
| F-02 | Window manager : ouvrir/fermer/minimiser/maximiser, drag, resize par bords, z-order, focus clavier, snap bords (8 px, moitiés G/D), animations ≤ 180 ms | P0 | 6 fenêtres ouvertes → P95 frame ≤ 16 ms ; `resize` au clavier aussi (flèches + Alt) ; focus visible | t_63780a2f |
| F-03 | Dock + menu démarrer + lancement des 6 apps + indicateur de fenêtre active | P0 | chaque app s'ouvre depuis le menu et depuis le dock ; clic sur l'icône d'une app `singleton` la focalise | t_63780a2f |
| F-04 | VFS noyau complet (§5.7) : open/read/write/stat/list/mkdir/rm/rename/watch, normalisation, quotas | P0 | CT-02, CT-03, CT-09, CT-10 verts | t_4bb3ee21 |
| F-05 | Persistance : OPFS (`webos/snapshot.A\|B` + `webos/meta`), repli IndexedDB, verrou mono-onglet | P0 | recharger la page restaure fichiers **et** session UI ; incognito/Safari sans OPFS → repli sans erreur bloquante | t_4bb3ee21 + t_63780a2f |
| F-06 | Tâches coopératives, canaux IPC, bus pub/sub | P0 | CT-04, CT-05, CT-06 verts ; 3 `demo.counter` s'exécutent en ordre round-robin déterministe | t_4bb3ee21 |
| F-07 | Terminal : 14 commandes §5.6 (`help ls cd pwd cat echo mkdir touch rm ps kill uptime df tree`), historique ↑/↓ (10), `clear` | P0 | `ls` montre `/home/user` ; `echo x > a.txt` puis `cat a.txt` rend `x` ; `ps` liste les tâches vivantes | t_63780a2f (via 0x60) |
| F-08 | Explorateur de fichiers : arborescence, double-clic → éditeur, créer/renommer/supprimer, rafraîchi par `fs.changed` | P0 | un fichier écrit par l'éditeur apparaît sans rechargement ; une écriture par l'agent (après confirmation) et une suppression depuis l'explorateur se reflètent en ≤ 1 s | t_63780a2f |
| F-09 | Éditeur de texte : ouvrir/sauvegarder (Ctrl+S), indicateur « modifié », sauvegarde dans VFS | P0 | ouvrir `notes.md`, modifier, Ctrl+S, recharger la page → contenu présent | t_63780a2f |
| F-10 | Calculatrice (4 opérations, %, ±, C, clavier) | P1 | 12 cas de test arithmétiques dont division par zéro → `Erreur` | t_63780a2f |
| F-11 | Centre de notifications + toasts (consomme `ui.notify`) | P1 | `bus_publish ui.notify` (hôte) → toast + entrée dans le centre, badge de non-lues | t_63780a2f |
| F-12 | Thème sombre (défaut) / clair + page Paramètres, persistés dans `settings.json` | P1 | basculer le thème, recharger → thème conservé | t_63780a2f |
| F-13 | Session UI persistée : fenêtres (position, taille, état, z), focus, drawer | P0 | ouvrir 3 apps, redimensionner, minimiser, recharger → état identique | t_63780a2f |
| F-14 | Runtime d'agent : boucle, budget, providers `mock` et `openai_compat`, streaming, annulation, erreurs | P0 | CT-08 vert ; mode mock sans réseau ni clé ; annulation en ≤ 1 tick ; budget `max_turns` respecté | t_0418cf73 |
| F-15 | 7 outils §5.8.1 | P0 | chaque outil : 1 test heureux + 1 test d'erreur (schéma, capacité) | t_0418cf73 |
| F-16 | Confirmation humaine + audit : dialogue modal (refus par défaut), journal JSONL + vue | P0 | aucune écriture agent sans confirmation ; refus → fichier inchangé + entrée `denied` ; audit listé dans l'UI | t_0418cf73 + t_63780a2f |
| F-17 | Panneau assistant (drawer) : fil, blocs d'outils repliables, streaming, Annuler, saisie, choix provider/modèle, clé masquée + avertissement | P0 | prompt « crée un fichier notes.md avec un plan de projet » → dialogue de confirmation → fichier créé, visible dans l'explorateur | t_63780a2f + t_0418cf73 |
| F-18 | Export / import du snapshot brut (`webos-<generation>.wos` = sortie exacte de `snapshot()`, réimport via `boot(cfg, octets)`) | P1 | exporter, vider le stockage, importer → VFS restauré | t_63780a2f |
| F-19 | Déploiement + docs : URL publique, CI verte, README (3 commandes), ARCHITECTURE lié, OUTILS.md, 2 guides, démo 60 s | P0 | URL charge < 5 s (connexion standard) ; CI verte sur `main` ; un tiers démarre en local en 3 commandes | t_2de3e85b |
| F-20 | Accessibilité : focus visible, contrastes AA, raccourcis clavier du WM (Alt+Tab, Ctrl+W, Ctrl+T) | P1 | audit clavier : toutes les actions de fenêtre atteignables ; contraste texte/fond ≥ 4,5:1 | t_63780a2f |
| F-21 | Indicateur d'état de sauvegarde dans le dock (idle / syncing / synced / error) | P2 | `fs.synced` → « enregistré » ≤ 1 s après la dernière frappe | t_63780a2f |

### 6.2 HORS périmètre v0.1 (avec raison et horizon)

| Élément | Raison | Horizon / condition d'entrée |
|---|---|---|
| Comptes, multi-utilisateurs, synchronisation distante | pas de backend (H-01) | v0.3 |
| Applications tierces (WASM userland), app store, paquets | capacités non-sandboxées (même espace mémoire) ; il faudrait un WASM par app + permissions | v0.2 après audit §8.6 |
| Conteneurs, processus préemptifs, threads/SMP | pas de préemption WASM ; threads = nightly + nightly `build-std` + SAB | v0.2 si profil le justifie |
| GPU avancé (WebGPU), compositeur canvas, 3D, jeux | budget de taille + complexité | v0.2+ |
| Réseau pour les apps (sockets, fetch arbitraire, WebSocket) | v1 : seul le provider LLM émet `http.fetch` | v0.2 |
| Navigateur web intégré, iframes tierces | COEP/CSP, complexité | hors v0.x |
| Accès au FS natif (File System Access API) | permissions navigateur, non nécessaires | v0.2 |
| Audio, Bluetooth, USB, webcam | hors sujet v1 | hors v0.x |
| Multi-onglets synchronisés, PWA/service worker hors-ligne | verrou mono-onglet (H-05) | v0.2 |
| i18n (en), RTL | français v1 (H-03) | v0.2 |
| Pipes, variables, boucles dans le shell | grammaire v1 limitée (§5.6) | v0.2 |
| Modèle local embarqué (WebGPU/WebLLM) | poids modèle ≫ budget | v0.2 |
| Éditeur riche (markdown preview, coloration syntaxique avancée) | F-09 minimal suffit | v0.2 |
| Chiffrement du VFS au repos, keychain | voir §8.5 | v0.2 |
| Signature cryptographique du snapshot | CRC32 suffit en v1 | v0.2 |
| Drag & drop de fichiers de l'OS | confort | v0.2 |
| Multi-sessions d'agent en parallèle | une seule session (`main`) en v1 | v0.2 (le modèle `session` par id le permet déjà) |
| Applications mobiles/tactiles dédiées | desktop d'abord (H-02) | hors v0.x |

### 6.3 Calendrier et jalons `[H]`

| Jalon | Date cible | Contenu | Carte / porteur |
|---|---|---|---|
| **J0** | **2026-12-28** | `ARCHITECTURE.md` v1.0 gelée (ce document) | t_793e468b ✅ |
| **J1** | **2027-01-09** | Noyau WASM chargeable dans un `index.html` : 3 tâches round-robin, VFS persistant, CT-01..CT-07, CT-10 verts ; fixture ABI partagée | t_4bb3ee21 |
| **J1b** | **2027-01-09** | Design system livré (tokens + composants + maquettes) | t_d3b006bc |
| **J2** | **2027-01-16** | Shell : WM + dock + 4 apps (terminal, fichiers, éditeur, calc) + session restaurée + thème + notifications | t_63780a2f |
| **J3** | **2027-01-19** | Runtime agent + 7 outils + panneau assistant + confirmation + audit ; CT-08 vert | t_0418cf73 |
| **J4** | **2027-01-24** | Démo en ligne : CI verte, URL publique, README/OUTILS, vidéo 60 s | t_2de3e85b |
| **MVP v0.1.0** | **2027-02-01** | Tag `v0.1.0` ; DoD §6.6 satisfait ; **9 jours de réserve** inclus | agent-orchestrator (t_b1be1c22) |

Durée : **5 semaines** (2026-12-28 → 2027-02-01). Les cartes J2/J3 sont prévues **en parallèle** après J1.

### 6.4 Budgets techniques (vérifiés en CI)

| Indicateur | Cible | Seuil d'échec | Mesure |
|---|---|---|---|
| `webos.wasm` release (brut) | ≤ 1,5 Mio | > 2,0 Mio | `stat` en CI |
| `webos.wasm` gzip | ≤ 600 Kio | > 800 Kio | CI |
| Bundle shell (JS+CSS) gzip | ≤ 250 Kio | > 400 Kio | rapport Vite |
| Poids total premier chargement | ≤ 1,1 Mio | > 1,6 Mio | Lighthouse |
| Interactif (P75, laptop, réseau filaire) | ≤ 2 s | > 4 s | Lighthouse |
| Boot → `sys.ready` | ≤ 300 ms | > 800 ms | `performance.mark` |
| Frame P95 avec 6 fenêtres | ≤ 16 ms | > 33 ms | trace Playwright |
| Tick noyau P95 | ≤ 4 ms | > 8 ms | compteur kernel (`tick_p95_us`) |
| Mémoire linéaire WASM | ≤ 128 Mio | > 192 Mio (plafond dur `max_mem_bytes` 256 Mio) | `memory.size()` |
| VFS : fichiers / taille | ≥ 1 000 / 8 Mio | — | test de charge (F-04) |
| Snapshot | ≤ 12 Mio ; restauration ≤ 150 ms typique (≤ 400 ms à 8 Mio) | > 600 ms | test de perf |
| Tâches simultanées | ≥ 16 | < 8 | test |
| Latence outil agent P95 (hors LLM) | ≤ 50 ms | > 200 ms | trace |
| Budget agent par tour utilisateur | ≤ 12 tours, ≤ 24 appels d'outils, contexte ≤ 32 k tokens, sortie ≤ 2 k tokens | dépassement non borné | config §5.9 |
| Couverture de tests `kernel` + `agent-runtime` (natif) | ≥ 70 % lignes | < 50 % | `cargo llvm-cov` |
| Lighthouse perf (démo) | ≥ 80 | < 70 | CI |

### 6.5 Charge estimée `[H]`

| Lot | Carte | Charge (j-personne) |
|---|---|---|
| Spécification & revue des contrats | t_793e468b | 1,5 |
| Design system & maquettes | t_d3b006bc | 3 |
| Noyau (sys-api, kernel, CLI, persistance, ABI) | t_4bb3ee21 | 8 |
| Shell graphique (WM, 6 apps, session, host OPFS/fetch) | t_63780a2f | 8 |
| Runtime d'agent (outils, providers, panneau, audit) | t_0418cf73 | 6 |
| Démo, CI, déploiement, docs, vidéo | t_2de3e85b | 4 |
| **Total** | | **30,5** |

Avec les cartes J2/J3 menées en parallèle, le chemin critique est **t_793e468b → t_4bb3ee21 → t_63780a2f → t_2de3e85b** (≈ 21 j calendaires hors parallélisme, ramené à 5 semaines avec réserve).

### 6.6 Definition of Done du MVP

1. Les 15 features **P0** sont vertes sur la démo en ligne, chacune avec son critère §6.1 vérifié.
2. CT-01 à CT-14 (§9.2) passent en CI.
3. Tous les budgets §6.4 sont dans la cible (les seuils d'échec sont bloquants en CI, sauf mention).
4. README : 3 commandes pour lancer en local ; URL de démo ; capture ; lien vers ce document ; `docs/OUTILS.md` ; guides « ajouter une app » et « ajouter un outil ».
5. Le scénario de 60 s (boot → terminal → fichier → agent résume) est rejouable sans clé API (provider mock).
6. **Conditions d'arrêt / escalade** : si le binaire dépasse 2 Mio après les optimisations, ou si le tick P95 dépasse 8 ms avec 6 fenêtres, ou si le chemin critique glisse de plus de 7 jours → arbitrage explicite sur `t_b1be1c22` (réduire P1/P2, pas P0).

---

## 7. Risques techniques et mitigations

### 7.1 Registre des risques

P = probabilité (H/M/L), I = impact (H/M/L), déclencheur = signal qui impose la revue.

| ID | Risque | P | I | Mitigation (référence) | Déclencheur |
|---|---|---|---|---|---|
| R-01 | **Pas de threads** : `std::thread` et concurrence réelle indisponibles sur `wasm32-unknown-unknown` en stable `[F]` | H | M | Ordonnanceur coopératif mono-thread (ADR-005, §4.3) ; quantum 5 ms ; pas de blocage ; revue de code « toute boucle doit `yield` » ; threads seulement en v0.2 via `wasm-bindgen-rayon` (nightly + `build-std`, cf. §7.2.1) | tick P95 > 8 ms |
| R-02 | **`SharedArrayBuffer` exige l'isolation cross-origin** (`COOP: same-origin` + `COEP: require-corp\|credentialless`) `[F]` | M (si activé) | H | v1 n'utilise **pas** SAB → **aucun en-tête requis** ; si v0.2 active les threads : poser les deux en-têtes, vérifier `crossOriginIsolated`, auto-héberger toutes les ressources (polices, images), prévoir un build de repli mono-thread, tester les deux chemins | demande de functionnalité « threads » |
| R-03 | **Pas d'accès disque direct** : le navigateur n'expose qu'un stockage par origine | H | H | OPFS via `navigator.storage.getDirectory` (async main-thread `createWritable` ; `createSyncAccessHandle` réservé aux dedicated workers) ; `caniuse` OPFS ≈ 95,8 % d'usage global, Safari ≥ 16,4, Firefox ≥ 111, Chrome ≥ 108 `[F]` ; repli IndexedDB ; repli mémoire + bannière ; `navigator.storage.persist()` ; quota affiché (`estimate()`) | `storage.write` en `EIO/ENOSPC` |
| R-04 | **Pas de processus** : tout partage le même espace WASM ; pas d'isolation entre tâches | H | M | « Processus » = tâche coopérative ; capacités (§5.1) = défense en profondeur, **pas** une sandbox (§8.6) ; pas d'apps tierces en v1 ; watchdog hôte 50 ms | toute demande d'app tierce |
| R-05 | **Trap WASM = crash total** de l'instance (`panic = abort` → `unreachable`) | M | H | `panic = "abort"` ; snapshot valide toujours ≤ 500 ms derrière (write-behind) ; l'hôte capture `RuntimeError`, recharge, `boot(cfg, snapshot)`, notifie « redémarrage après plantage » ; test CI qui force un panic | tout panic vu en démo |
| R-06 | **Mémoire** : wasm32 plafonné à 4 Gio, `memory.grow` coûteux, fuites possibles | M | M | Plafond 256 Mio (`limits.max_mem_bytes`) ; VFS 8 Mio ; pas d'allocation dans la boucle chaude ; `memory.size()` suivi en CI | > 128 Mio après 10 min |
| R-07 | **Taille du binaire WASM** | M | M | `opt-level="z"`, `lto="fat"`, `codegen-units=1`, `panic="abort"`, `strip`, `wasm-opt -Oz` ; pas de framework dans le wasm ; `serde_json` seul ; budget CI 1,5 Mio (échec > 2 Mio) | binaire > 1,5 Mio |
| R-08 | **Coût de la frontière JSON** (parse/serialize à chaque syscall) | M | M | Syscalls grossiers (ex. `fs.write` par blocs, `term_exec` en un appel) ; cible tick P95 ≤ 4 ms ; si insuffisant : passer les gros buffer via `serde-wasm-bindgen` **derrière le même contrat** (adaptateur, pas de changement de schéma) | tick P95 > 4 ms |
| R-09 | **Clé API dans le navigateur** (XSS, extension malveillante, partage d'écran) | M | M | Jamais de clé dans le build ; saisie utilisateur dans un champ masqué ; `localStorage` avec avertissement explicite (« lisible par toute XSS sur cette origine ») ; jamais dans le VFS, le snapshot, les logs, l'audit (digest seulement) ; démo publique en **mock** par défaut ; CSP `default-src 'self'; connect-src 'self' https:; img-src 'self' data:; object-src 'none'; base-uri 'none'` (restreindre `connect-src` à l'origine du `base_url` si strict) | toute clé trouvée dans un artefact |
| R-10 | **CORS des API LLM en direct** : Anthropic exige `anthropic-dangerous-direct-browser-access: true` et certaines organisations bloquent les requêtes navigateur `[F]` ; OpenAI-compatible dépend du fournisseur `[?]` | H | M | Provider `mock` par défaut ; message d'erreur explicite au shell (`LLM_CORS`) ; champ `base_url` libre (proxy personnel possible) ; documentation des prérequis dans `docs/OUTILS.md` | erreur CORS en démo |
| R-11 | **Compatibilité navigateurs** (OPFS/IDB, `navigator.locks`) | M | M | Matrice §7.3 ; feature detection en cascade (OPFS → IDB → mémoire) ; tests headless Chrome en CI ; cible Safari ≥ 16.4 assumée | bug sur navigateur cible |
| R-12 | **Multi-onglets** : deux noyaux écrivent le même stockage | M | H | `navigator.locks` « webos-writer » ; verrou refusé → lecture seule + bannière (§5.7.5) | ouverture de 2 onglets |
| R-13 | **Éviction du stockage** (stockage « best-effort ») | M | H | `navigator.storage.persist()` demandé au premier lancement ; affichage usage/quota ; export du snapshot (F-18) ; bannière si `persisted === false` | `persist()` refuse |
| R-14 | **Taille/format du snapshot** (base64 + JSON, 33 % de surcoût) | M | M | VFS borné à 8 Mio → snapshot ≤ 12 Mio ; slots A/B + CRC32 ; restauration mesurée en CI | snapshot > 10 Mio |
| R-15 | **Dérive de périmètre** (« OS complet ») | H | M | §1.2, §6.2 liste explicite du hors-scope ; DoD §6.6 ; tout ajout passe par un ADR | demande hors §6.1 |
| R-16 | **FOMO Blood / bascule prématurée** | M | M | ADR-002 : décision datée + 5 conditions de bascule + revue trimestrielle 2027-03-31 | nouvelle version Blood |
| R-17 | **Agent destructeur ou hallucinant** | M | H | Confirmation obligatoire pour `Mutating`/`Network` ; refus par défaut ; aperçu exact ; audit ; pas de `rm` exposé à l'agent ; limites de débit ; budget de tours | tout `fs.write` non confirmé dans l'audit |
| R-18 | **Injection de prompt** via le contenu de fichiers lus | M | M | Les sorties d'outils sont des **données**, rappelé dans le message système ; les actions restent soumises à confirmation visuelle ; rendu DOM par `textContent` ; audit systématique | action inattendue proposée par l'agent |
| R-19 | **Fournisseur LLM indisponible / 429 / latence** | H | M | Mode mock ; 1 retry sur 429 ; timeout 30 s ; `agent.error` affiché ; bouton Annuler ; budget de tours | 2 échecs consécutifs en démo |
| R-20 | **Testabilité WASM** (`wasm-bindgen-test` dépend d'un navigateur headless) | M | M | Toute la logique (`kernel`, `agent-runtime`, `sys-api`) est en lib Rust testable en natif avec `MockHost` ; `wasm-bindgen-test` seulement pour l'adaptateur ; Playwright optionnel | tests qui ne passent qu'en natif |
| R-21 | **Outillage `wasm-pack 0.15.x`** (jeune, évolue vite) `[F]` | M | L | Épingler la version dans `Cargo.lock` + `rust-toolchain.toml` ; chemin de repli documenté (`cargo build` + `wasm-bindgen-cli`) | changement cassant d'une montée |
| R-22 | **Sécurité de l'API outil typée `term.exec`** (exécution shell) | M | M | Grammaire fermée (pas d'évaluation arbitraire) ; capacités de l'appelant ; confirmation ; sortie tronquée ; pas de pipes ni subshell | toute demande de « commande libre » |

### 7.2 Focus WASM (les 5 points exigés par la carte)

#### 7.2.1 Pas de threads par défaut
- Le `std` Rust pour `wasm32-unknown-unknown` est compilé **sans threads** ; `std::thread::spawn` n'existe pas sur cette cible ; `Instant::now`/`SystemTime` ne fonctionnent pas `[F]`.
- Les threads WASM existent dans les navigateurs (Baseline depuis 2024-06-13 ; Chrome 74, Firefox 79, Safari 15.2) `[F]`, mais en Rust ils exigent : toolchain **nightly**, `-Z build-std`, `+atomics,+bulk-memory`, mémoire partagée avec `--max-memory`, et une glue JS qui instancie le module dans chaque `Worker` (`wasm-bindgen-rayon`, `--target web`) `[F]`.
- **Décision v1** : aucun thread. Concurrence = coopérative + hostcalls. Réévaluation uniquement si le profil montre une tâche CPU > 8 ms/frame.

#### 7.2.2 `SharedArrayBuffer` + COOP/COEP
- `SharedArrayBuffer` (et `WebAssembly.Memory` `{shared:true}`) n'est disponible que dans un contexte **cross-origin isolated** : HTTPS + `Cross-Origin-Opener-Policy: same-origin` + `Cross-Origin-Embedder-Policy: require-corp` (ou `credentialless`) `[F]`. Vérification runtime : `window.crossOriginIsolated`.
- Effet de bord : **toute** sous-ressource cross-origin (police, image, script, iframe) doit être servie avec CORP ou CORS → les CDN sans en-têtes cassent.
- **Décision v1** : pas de SAB → **pas de COOP/COEP en v1** (aucune contrainte d'en-têtes sur GitHub Pages/Cloudflare Pages ; à documenter explicitement dans le README et dans `t_2de3e85b` cas 2).
- Si v0.2 bascule : ajouter les en-têtes, auto-héberger 100 % des ressources, détecter `crossOriginIsolated`, et conserver un build mono-thread de repli (même API JS, deux paquets).

#### 7.2.3 Pas d'accès disque → OPFS / IndexedDB
- Il n'y a **pas** de système de fichiers natif : le stockage par origine (OPFS ou IndexedDB) est la seule persistance. `localStorage` est **interdit pour les données** (≈ 5 Mio, synchrone, bloque le thread) — utilisé uniquement pour la clé API.
- OPFS : `navigator.storage.getDirectory()` ; écriture asynchrone en thread principal via `createWritable()` ; `createSyncAccessHandle()` (rapide, synchrone) **uniquement dans un dedicated worker** `[F]` ; usage global ≈ 95,8 % (Safari ≥ 16,4, Firefox ≥ 111, Chrome ≥ 108) `[F]`.
- Stratégie : snapshot complet en write-behind (débounce 500 ms), rotation A/B + `webos/meta` en dernier, CRC32 ; au boot l'hôte charge le snapshot et l'injecte dans `boot()` — le noyau ne fait aucune lecture hôte bloquante.
- Repli : IndexedDB → mémoire seule + bannière. `navigator.storage.persist()` pour éviter l'éviction ; `navigator.locks` pour le mono-onglet.

#### 7.2.4 Pas de processus
- Pas de `fork`/`exec`, pas de mémoire virtuelle par tâche, pas de signaux, pas de préemption : une tâche qui ne rend pas la main bloque tout le noyau (et donc l'OS).
- Mitigation : ordonnanceur coopératif (quantum 5 ms, `yield` explicite, états `Blocked` typés), budget de `tick` 8 ms, watchdog 50 ms côté hôte, interdiction des boucles non coopératives en revue de code, `kill("kill")` pour libérer immédiatement.
- Isolation : le seul vrai mur mémoire est la frontière du module WASM (noyau/agents ↔ shell JS). Entre tâches, l'isolation est **logique** (capacités §5.1) — voir §8.6.
- Conséquence assumée : « `ps` » liste des tâches coopératives, pas des processus du système.

#### 7.2.5 Mémoire, panic, taille, déterminisme (compléments)
- `panic = "abort"` ; un panic traverse la frontière en `RuntimeError` (trap) ; pas de `catch_unwind` fiable en wasm.
- `u32`/`usize` = 32 bits par défaut : éviter les calculs d'offsets non bornés (pointer out of bounds = trap).
- `i32/i64/f32/f64` natifs ; `i128/u128` compilés en libcalls (à éviter dans les boucles chaudes) ; pas de SIMD en v1 (option `+simd128` à évaluer pour le texte).
- Pas d'horloge fiable dans le noyau : tout le temps vient de `tick(now_ms)` ; `performance.now()` côté hôte a une résolution réduite sans isolation (≈ 100 µs) — suffisant pour nos budgets.

### 7.3 Matrice de compatibilité navigateurs (v0.1)

| Navigateur | Version min | OPFS (`getDirectory` + `createWritable`) | `createSyncAccessHandle` | `navigator.locks` | Statut v0.1 |
|---|---|---|---|---|---|
| Chrome / Edge desktop | ≥ 108 | ✅ | ✅ (worker seulement) | ✅ | **supporté (référence CI)** |
| Firefox desktop | ≥ 111 | ✅ | ✅ (worker seulement) | ✅ | supporté |
| Safari desktop | ≥ 16,4 | ⚠️ `getDirectory` ✅, `createWritable` ❌ avant Safari 26 `[?]` → worker `createSyncAccessHandle`, sinon repli IndexedDB | ✅ (worker seulement) | ✅ | supporté avec repli (test manuel avant release) |
| Chrome Android | ≥ 108 | ✅ (voir caniuse) | ✅ | ✅ | best-effort |
| Safari iOS | ≥ 16,4 | ✅ | ✅ | ✅ | best-effort |
| Firefox Android | ≥ 111 | ✅ | ✅ | ✅ | best-effort |
| Navigateur sans OPFS | — | ❌ | ❌ | — | repli IndexedDB puis mémoire |

Sources : `caniuse` OPFS et `FileSystemSyncAccessHandle`, MDN, consultés le 2026-12-28 `[F]`. **Revérifier avant release** (§12).

---

## 8. Sécurité et garde-fous (ADR-009)

### 8.1 Modèle de menaces (v1)

| Actif | Menace | Mitigation |
|---|---|---|
| Fichiers de l'utilisateur (VFS, OPFS) | action destructrice de l'agent, bug de l'app | confirmation par défaut, pas de `rm` pour l'agent (v1), audit, snapshot A/B |
| Clé API | XSS, extension, capture d'écran, log | §8.5 ; jamais dans le VFS/snapshot/logs ; masquée ; CSP |
| Intégrité du DOM | rendu HTML de contenu fichier/agent | `textContent` obligatoire (§5.10.1) |
| Disponibilité de l'OS | boucle infinie, panic, fuite mémoire | watchdog, budgets, snapshots, plafonds |
| Vie privée | clé ou contenu envoyé à un tiers | seul `http.fetch` vers `base_url` configuré par l'utilisateur ; provider mock par défaut ; aucun télémétrie |
| **Hors modèle** | code tiers malveillant dans le même WASM | **non protégé** en v1 : pas d'apps tierces (§6.2) ; voir §8.6 |

### 8.2 Capacités et classes d'effet
Voir §5.1 (capacités) et §5.8.1 (classes d'effet par outil). Règle : défaut **refuser** ; l'hôte a toutes les capacités ; une tâche ne dépasse jamais ses capacités.

### 8.3 Confirmation humaine
Voir §5.8.3. Trois garanties testables : (a) aucun `fs.write`/`term.exec` d'agent sans `decision ∈ {confirmed, auto}` dans l'audit ; (b) le bouton par défaut au clavier est **Refuser** ; (c) chaque confirmation est liée à un `call_id` unique et consommée une fois.

### 8.4 Journal d'audit
Format `AuditEntry` §5.8.4 ; chemin `/var/log/agent/audit.jsonl` ; rétention 500 entrées ; jamais de valeur d'argument brute (digest seulement + `summary` whitelisté) ; visible dans l'UI (onglet « Journal » du drawer).

### 8.5 Clés API
1. Jamais dans un artefact livré, un log, un snapshot, un message d'erreur ou un event.
2. Stockées `localStorage` sous `webos.llm_key.<provider>` **uniquement** après consentement explicite d'un écran d'avertissement (texte : « la clé est lisible par tout script exécuté sur cette origine ; utilisez une clé dédiée avec quota »).
3. Effacées par le bouton « Oublier la clé » (Paramètres).
4. Transport par `agent_configure` en mémoire seulement ; non persistant (§5.6, 0x50).
5. En-têtes `Authorization`/`x-api-key` injectés par l'hôte au moment du `http.fetch`, jamais recopiés dans un message.

### 8.6 Limites honnêtes
- L'isolation entre tâches, apps intégrées et agent est **logique** (capacités + discipline de code), pas matérielle : tout s'exécute dans le même module WASM avec la même mémoire linéaire.
- La frontière **réelle** est WASM ↔ DOM/JS et l'origine du navigateur (same-origin policy, CSP).
- Conséquence : **aucune application tierce** n'est chargée en v1 ; en ajouter une exigerait au minimum un module WASM par app (instance séparée), un pont d'appels sérialisé, et une revue de sécurité dédiée.

---

## 9. Vérification

### 9.1 Stratégie de tests par couche

| Couche | Tests | Outil | Où en CI |
|---|---|---|---|
| `sys-api` | types, sérialisation JSON des fixtures, tables d'Erreur ↔ nom | `cargo test` natif | bloquant |
| `kernel` | unitaires (VFS, chemins, quotas, scheduler, IPC, bus, CLI) + intégration (boot→écriture→sync→snapshot→restore) avec `MockHost` | `cargo test` natif | bloquant |
| `kernel` (adaptateur) | 5 tests navigateur : boot, round-robin, FS persistant, outbox, `term_exec` | `wasm-bindgen-test` (headless Chrome) | bloquant |
| `agent-runtime` | boucle avec `MockLlm` et `MockHost` : tool call valide, args invalides, refus, annulation, budget, audit | `cargo test` natif | bloquant |
| `apps/shell` (contrat) | `mock-kernel.ts` (cas de forme CT-03, CT-05, CT-12) ; rejeu des fixtures CT-01..CT-14 sur le vrai `webos.wasm` via Playwright ; test Vitest de `session.ts` (CT-11) | Vitest + Playwright | bloquant |
| E2E | scénario 60 s : boot, terminal, `echo`, éditeur, agent mock (confirmation), recharge | Playwright | bloquant sur `main` |
| Perf & taille | budgets §6.4 | script CI | seuils d'échec |
| Sécurité | recherche de motif `sk-`/`api_key` dans le build, vérif. `textContent` par revue | script + revue | bloquant |

### 9.2 Suite de conformité des contrats (fixtures `docs/contracts/fixtures/`)

Les cas **CT-01..CT-10 et CT-12..CT-14** sont des fixtures JSON (`docs/contracts/fixtures/`) : `steps` (`boot`/`syscall`/`tick`/`poll_outbox`/`complete_hostcall`), `expected_outbox`, `expected_reply`. Le noyau Rust est l'oracle ; le `mock-kernel.ts` n'est comparé qu'aux cas de forme **CT-03, CT-05, CT-12** (charge du mock : 1 j inclus dans `t_63780a2f`). **CT-11** est un test shell (Vitest + Playwright, §9.1), hors fixtures ABI.

| ID | Entrée (résumé) | Attendu |
|---|---|---|
| CT-01 | `boot(cfg {boot_ms: 1700000000000}, null)` ; `tick(1700000000001)` ; `poll_outbox()` ; `syscall(0x40)` | `BootReport.ok = true`, `warnings = []` ; outbox contient `sys.ready {abi:1}` ; `sys_uptime` → `uptime_ms = 1`, `generation = 0` |
| CT-02 | `fs_open(/home/user/a.md, create:true, write:true)` → `fs_write("hi")` → `fs_close` → `fs_stat` → `fs_list(/home/user)` | `written=2`, `stat.size=2`, `entries` contient `a.md` ; outbox contient 2 `fs.changed` (`created` gen 1, puis `modified` gen 2 ; les créations de `init` ne comptent pas, §5.7.2) |
| CT-03 | `fs_stat("/home/user/absent")` | `{ok:false, err:{code:2, name:"ENOENT"}}` |
| CT-04 | `spawn` 3× `demo.counter {n:3}` ; `tick` répétés ; `poll_outbox` | 3 `task.exited {code:0}` ; ordre `task.spawned` = ordre `task.exited` = ordre de spawn ; `task_info(pid).turns = 3` pour chacune (exact) ; aucun `task.exited` avant que les 3 aient tourné |
| CT-05 | `channel_create {capacity:1}` ; `channel_send` (block=false) ×2 ; `channel_recv` ×2 | 1er send `ok`, 2e `{err:{code:22, name:"EAGAIN"}}` ; recv rend les messages dans l'ordre FIFO ; 3e recv → `msg:null` |
| CT-06 | `bus_subscribe {pattern:"ui.notify", sink:"host"}` ; `bus_publish ui.notify {…}` puis `bus_publish ui.open_app {…}` (origine H, capacité `ui.control`) | l'outbox contient **un seul** événement `ui.notify` (avec `sub_id`), pas `ui.open_app` ; les topics réservés (`fs.*`, `agent.*`) sont testés par les tests Rust internes |
| CT-07 | instance 1 : écrire 2 fichiers, `snapshot()` → octets ; instance WASM **neuve** : `boot(cfg, octets)` ; `fs_list` ; `syscall(0x40)` | `restored=true`, `warnings=[]` ; mêmes entrées ; `generation` conservée |
| CT-08 | `agent_configure {session:"main", provider:"mock"}` ; `agent_send("crée un fichier notes.md")` ; `tick` ; `agent_confirm {approved:false}` ; relancer `agent_send` + `approved:true` | 1er passage : `agent.confirm.requested` puis `agent.audit.decision="denied"`, fichier absent ; 2e passage : `agent.audit.decision="confirmed"`, `fs.list("/home/user")` contient `notes.md` ; 1 ligne dans `/var/log/agent/audit.jsonl` par tentative |
| CT-09 | `fs_open("/", read=true)` ; `fs_rm("/")` | `EISDIR` (15) ; `EPERM` (1) |
| CT-10 | `fs_stat("/home/user/../../../etc/passwd")` ; `fs_stat("/home/user/../..")` | `EINVAL` (6) pour le `..` qui franchit la racine ; `fs_stat("/home/user/../..")` → `ok`, `kind:"dir"`, `path:"/"` |
| CT-11 | *(test shell, hors fixtures ABI)* snapshot contenant `/system/ui/session.json` (3 fenêtres) | le shell recrée 3 fenêtres bornées au viewport, même `z`, même `focused` |
| CT-12 | `syscall(0x99)` ; `version`/`abi_version` | `ENOSYS` (8) ; `abi_version() === 1` ; `abi` de `BootReport === 1` |
| CT-13 | `fs_write` jusqu'à dépasser `max_file_bytes` (512 Kio) | `EQUOTA` (19) ; écriture atomique : la taille du fichier est inchangée |
| CT-14 | `term_exec {line:"echo hello > /home/user/b.txt", cwd:"/home/user"}` puis `cat b.txt` ; `term_exec {line:"ps"}` | 1er `exit_code=0` ; 2e `stdout="hello\n"` ; `ps` liste au moins `fs.autosync` (et `agent.session` si configurée) ; `init` (arrêtée) n'est plus listée |

### 9.3 CI (voir `t_2de3e85b`)

`fmt --check` → `clippy -D warnings` → `cargo test` natif → `wasm-pack test --headless --chrome` → `wasm-pack build --release` → `wasm-opt -Oz` → contrôle de taille → `vitest` + `playwright` (fixtures, E2E) → Lighthouse → déploiement (Pages) → publication de l'artefact.

### 9.4 Audit d'acceptation de ce document (OUI/NON, sans note)

| Critère d'acceptation de la carte `t_793e468b` | Vérification | Statut |
|---|---|---|
| « blood » clarifié : hypothèses listées et tranchées | §2.1 (H1–H6), §2.3 décision + 5 conditions de bascule | **OUI** |
| Décision de stack tranchée et justifiée (perf, écosystème WASM, taille, bindings IA, maintenabilité) | §3.1 pondérations, §3.2 matrice 5 options, §3.3 décision hybride, §3.4 conséquences | **OUI** |
| Périmètre MVP daté/chiffré | §6.1 (21 features, critères), §6.2 hors-scope, §6.3 dates, §6.4 budgets chiffrés, §6.5 charge | **OUI** |
| Contrats noyau écrits (syscalls/traps) | §5.6 table 0x00–0x60 (dont groupe 0x60 CLI), §5.2 ABI L0, §5.3 hostcalls, §5.4 bus, §5.5 IPC, §5.7 VFS, §4.3 « pas de traps matériels » | **OUI** |
| Contrats shell écrits | §5.10 (`AppContext`, `AppDefinition`, events, `session.json`, `settings.json`) | **OUI** |
| Contrats agents écrits | §5.8 (7 outils + schémas + confirmation + audit), §5.9 (`LlmProvider`, boucle, budgets), §5.6 groupe 0x50 | **OUI** |
| Contrats **relus** | auto-audit (v1.0) puis **revue contradictoire indépendante** (sub-agent relecteur, 2026-12-28) : 53 constats (8 bloquants, 37 majeurs, 8 mineurs) → tous traités en v1.1 (§13) ; **contre-lecture demandée** aux implémenteurs (`t_4bb3ee21`, `t_63780a2f`, `t_0418cf73`, `t_2de3e85b`) via commentaires kanban — soldée par un commentaire sur `t_793e468b` avant J1 | **OUI (auto + revue indépendante) / EN ATTENTE (contre-lecture implémenteurs)** |
| Risques WASM couverts avec mitigation | §7.1 R-01..R-22 ; §7.2.1 threads, §7.2.2 SAB/COOP/COEP, §7.2.3 OPFS/IDB, §7.2.4 processus, §7.2.5 mémoire/panic | **OUI** |
| Cas de test fournis pour les contrats | §9.2 CT-01..CT-14 | **OUI** |
| Sources des faits périssables datées + instruction de revérification | §12 | **OUI** |
| Aucun identifiant des cartes en aval laissé sans définition | `spawn` 0x00, `send()` ≙ `channel_send` 0x11, `fs::*` ≙ 0x20–0x2B, `on_event` ≙ `bus_subscribe` 0x15 + `HostEffect.type="event"` (encadré §5.2), `fs.read/write/list`, `term.exec`, `ui.notify/ui.open_app` §5.8.1 + topics, `sys.uptime` 0x40 / outil, `LlmProvider` §5.9, `OPFS` §5.7.5, `COOP/COEP` §7.2.2 | **OUI** |

**Réserves connues (à trancher avant J1)** : (1) le format du snapshot (base64 dans JSON) pourra être remplacé par un format binaire si R-14 se matérialise sans changer le contrat `boot/snapshot` ; (2) la parité exacte des noms d'outils (`fs.read` etc., imposés par la carte `t_0418cf73`) avec les noms de syscalls (`fs_read`) est volontaire : côté outil point, côté syscall underscore.

---

## 10. Journal des décisions (ADR)

### 10.1 Tableau récapitulatif

| ADR | Décision | Statut | Date |
|---|---|---|---|
| ADR-001 | Nom de code provisoire `webos` ; positionnement « OS utilisateur dans l'onglet », le navigateur est le matériel (HAL) | Acceptée | 2026-12-28 |
| ADR-002 | « blood » = langage Blood (`anomalyco/blood`) ; **écarté pour v1** ; veille trimestrielle (2027-03-31) + 5 conditions de bascule | Acceptée | 2026-12-28 |
| ADR-003 | Stack : **Rust stable + `wasm32-unknown-unknown` + `wasm-bindgen`/`wasm-pack`** pour noyau/agents ; **TypeScript + Vite** pour le shell DOM ; Zig/Blood/TS-noyau écartés | Acceptée | 2026-12-28 |
| ADR-004 | Monorepo : `crates/{sys-api, kernel, agent-runtime, webos-wasm}`, `apps/shell`, `design`, `docs` | Acceptée | 2026-12-28 |
| ADR-005 | Modèle d'exécution : mono-thread coopératif, `tick` rAF, quantum 5 ms, budget 8 ms ; **pas de threads/SAB/COOP-COEP en v1** | Acceptée | 2026-12-28 |
| ADR-006 | Frontière JS↔WASM = **ABI JSON v1** (`syscall(nr, args)`, outbox, hostcall) + fixtures partagées + `mock-kernel.ts` | Acceptée | 2026-12-28 |
| ADR-007 | Persistance : OPFS prioritaire (`webos/snapshot.A\|B` + `webos/meta`, write-behind 500 ms), repli IndexedDB puis mémoire ; `navigator.locks` mono-onglet ; pas de `localStorage` pour les données | Acceptée | 2026-12-28 |
| ADR-008 | IPC = canaux bornés + bus pub/sub à topics `a.b.c` (filtres `*`/`>`), livraison FIFO au plus une fois, pas de rejeu | Acceptée | 2026-12-28 |
| ADR-009 | Sécurité agents : capacités + classes d'effet + confirmation humaine par appel + audit JSONL sans valeurs sensibles | Acceptée | 2026-12-28 |
| ADR-010 | Le shell est **`apps/shell` en TypeScript** (pas de crate Rust pour le DOM) — réconcilie la mention « crate/app-shell » de `t_63780a2f` | Acceptée | 2026-12-28 |
| ADR-011 | L'interpréteur de commandes (`term_exec`, 0x60) vit dans le **noyau Rust** ; le terminal UI et l'outil `term.exec` sont des clients minces | Acceptée | 2026-12-28 |
| ADR-012 | LLM : `LlmProvider` + providers `mock` (défaut, zéro réseau) et `openai_compat` (BYOK navigateur, SSE) ; pas de proxy serveur en v1 | Acceptée | 2026-12-28 |
| ADR-013 | Versionnement des contrats : `ABI_VERSION = 1`, évolutions additives seulement, breaking → v2 + fixtures ; procédure §5.11 | Acceptée | 2026-12-28 |
| ADR-014 | Budgets : binaire ≤ 1,5 Mio, tick P95 ≤ 4 ms, VFS 8 Mio, snapshot ≤ 12 Mio, budget agent 12 tours / 32 k tokens | Acceptée | 2026-12-28 |

### 10.2 Fiches détaillées

**ADR-001 — Positionnement.** *Contexte* : demande « OS moderne … navigateur ». *Décision* : OS utilisateur dans l'onglet ; le navigateur fournit le stockage, le réseau, l'ordonnancement des frames ; rien ne tourne hors du bac à sable du navigateur. *Conséquences* : « syscalls/traps » sont des appels d'API, pas des instructions privilégiées ; la sécurité repose sur l'origine et la frontière WASM (§8.6) ; nom provisoire.

**ADR-002 — Blood.** *Contexte* : §2. *Décision* : écarté pour v1. *Conséquences* : dépendance à l'écosystème Rust ; contrats gardés indépendants du langage pour réduire le coût d'une bascule ; revue 2027-03-31.

**ADR-003 — Stack.** *Contexte* : §3. *Décision* : hybride Rust/WASM + TS. *Conséquences* : deux toolchains (rustup + node) ; l'ABI JSON devient le point de couplage critique → fixtures partagées ; une seule cible de compilation WASM (`crates/webos-wasm`).

**ADR-004 — Monorepo.** *Contexte* : travail parallèle de 4 cartes. *Décision* : workspace Cargo + pnpm/npm workspace pour `apps/shell`. *Conséquences* : `sys-api` sans `wasm-bindgen` (testable en natif) ; `webos-wasm` dépend de `kernel` et `agent-runtime` ; `apps/shell` consomme `webos-wasm/pkg`.

**ADR-005 — Exécution.** *Contexte* : threads Rust indisponibles en stable `[F]`. *Décision* : coopératif. *Conséquences* : toute logique longue doit être découpée en étapes ; budget de tick vérifié en CI ; COOP/COEP inutile en v1.

**ADR-006 — ABI.** *Contexte* : permettre le développement parallèle du shell contre un faux noyau. *Décision* : JSON sur chaînes (simple, versionnable, identique en Rust et TS), outbox tirée (pas de callbacks). *Conséquences* : coût de sérialisation (R-08) ; `mock-kernel.ts` est un livrable de test de première classe ; optimisation possible sans changement de contrat.

**ADR-007 — Persistance.** *Contexte* : pas de disque, stockage par origine. *Décision* : snapshot complet A/B + `webos/meta` ; l'hôte écrit, le noyau décide. *Conséquences* : perte maximale ≈ 500 ms de frappe + une rotation ; le format de snapshot interne peut évoluer (en-tête `WOS1` + `abi`).

**ADR-008 — IPC/bus.** *Contexte* : messages typés + événements. *Décision* : enveloppe (`kind` + payload JSON) et topics filtrables. *Conséquences* : pas de typage fort au transport (validation par `kind` côté consommateur) ; les `kind` réservés sont listés §5.5.

**ADR-009 — Sécurité agents.** *Contexte* : un agent qui écrit des fichiers. *Décision* : défaut refus, confirmation par appel, audit sans valeurs. *Conséquences* : friction assumée sur `fs.write`/`term.exec` ; `auto_approve` existe mais n'est pas persisté ; le journal d'audit est un artefact utilisateur.

**ADR-010 — Shell en TS.** *Contexte* : carte `t_63780a2f` mentionne « crate/app-shell » ; le DOM est la spécialité de TS. *Décision* : `apps/shell` en TS ; la logique d'état UI (session, z-order, persistance) reste dans `apps/shell/src/shell/` et est testée par Vitest. *Conséquences* : pas de crate Rust pour le DOM ; la persistance passe par les syscalls VFS (donc testable).

**ADR-011 — CLI dans le noyau.** *Contexte* : deux clients du même langage de commandes (terminal UI et outil agent `term.exec`). *Décision* : une seule implémentation, dans `kernel` (syscall 0x60). *Conséquences* : `t_4bb3ee21` inclut la grammaire §5.6 ; le terminal UI est mince (saisie, historique, rendu, `clear`).

**ADR-012 — LLM.** *Contexte* : pas de backend (H-01) ; CI hors-ligne. *Décision* : trait `LlmProvider`, mock obligatoire, `openai_compat` via `http.fetch` hôte. *Conséquences* : contrainte CORS documentée (R-10) ; la clé API est un problème utilisateur explicité (§8.5).

**ADR-013 — Versionnement.** *Décision* : `ABI_VERSION = 1` ; additif autorisé ; breaking = v2. *Conséquences* : toute PR qui touche §5 met à jour `abi-v1.json` + fixture.

**ADR-014 — Budgets.** *Contexte* : §6.4. *Décision* : budgets figés et bloquants en CI. *Conséquences* : toute demande de fonctionnalité alourdissant le WASM passe par un arbitrage de budget.

---

## 11. Glossaire

| Terme | Définition |
|---|---|
| **HAL** | Ici : le navigateur et son hôte JS (stockage, réseau, frames, horloge). |
| **ABI L0** | Frontière d'appel JS ↔ WASM (§5.2) : `abi_version`, `version`, `boot`, `tick`, `syscall`, `poll_outbox`, `complete_hostcall`, `progress_hostcall`, `snapshot`. |
| **Hostcall** | Opération initiée par le noyau et exécutée par l'hôte (`storage.*`, `http.fetch`, `log.emit`) (§5.3). |
| **Outbox** | File d'effets sortants (hostcalls + événements abonnés par l'hôte) vidée par `poll_outbox()`. |
| **Tâche** | Unité d'exécution coopérative du noyau (`Pid`), équivalent de « processus » en v1. |
| **VFS** | Système de fichiers virtuel en mémoire, persisté par snapshots. |
| **Snapshot** | Sérialisation binaire complète du VFS et des métadonnées (`WOS1`), écrite dans `webos/snapshot.A\|B` côté OPFS. |
| **Génération** | Compteur monotone incrémenté à chaque mutation VFS réussie. |
| **Capacité** | Droit logique porté par une tâche (`fs.read`, …) (§5.1). |
| **Classe d'effet** | Nature d'un outil : `ReadOnly`, `Mutating`, `Network`, `UiControl` (§5.8). |
| **Contexte d'agent** | La session utilisateur (texte) + l'historique des messages envoyés au LLM. |
| **OPFS** | Origin Private File System (`navigator.storage.getDirectory()`). |
| **Fixture** | Cas de test JSON partagé Rust ↔ TS décrivant une suite d'appels ABI et les résultats attendus. |
| **Cross-origin isolation** | État du document quand `COOP: same-origin` + `COEP: require-corp` sont servis ; requis pour `SharedArrayBuffer`. |

---

## 12. Sources et vérification des faits périssables

| Fait (valeur retenue au 2026-12-28) | Source | Consultée | À revérifier avant |
|---|---|---|---|
| Blood (`anomalyco/blood`) : créé 2026-12-12, 19 514 étoiles, 3 558 issues, pré-alpha, « no backward compatibility before 1.0 », « ownership checker has known gaps », « crypto/TLS unaudited », `wasm32-unknown` testé CI via `ui-preview`, -25/-27 % gzip vs Rust (benchmark éditeur), pas de PR externes, MIT | github.com/anomalyco/blood (README) ; github.com/anomalyco/blood/blob/dev/docs/targets.md | 2026-12-28 | tout changement de version Blood (veille trimestrielle 2027-03-31) |
| `wasm-bindgen` 0.2.131 (2026-12-24), MSRV 1.81 | crates.io/crates/wasm-bindgen ; release GitHub 0.2.131 | 2026-12-28 | à chaque montée de version (`Cargo.lock`) |
| `wasm-pack` 0.15.2 (2026-12-16) | crates.io/crates/wasm-pack ; release GitHub v0.15.2 | 2026-12-28 | à chaque montée |
| OPFS : usage global ≈ 95,8 % ; Chrome/Edge ≥ 108, Firefox ≥ 111, Safari ≥ 16,4 ; `createSyncAccessHandle` : Chrome/Edge ≥ 102, Firefox ≥ 111, Safari ≥ 15,2, **dedicated worker uniquement** ; `createWritable` : absent de Safari avant la version 26 selon la relève du relecteur (2026-12-28) `[?]` — non revérifié dans cette session ; la conception n'en dépend pas (détection feature + repli worker/IndexedDB) | caniuse.com (wf-origin-private-file-system, mdn-api_filesystemsyncaccesshandle) ; MDN File System API ; relecture interne 2026-12-28 | 2026-12-28 | avant release (J4) |
| `SharedArrayBuffer` : requiert un contexte sécurisé **cross-origin isolated** : `Cross-Origin-Opener-Policy: same-origin` + `Cross-Origin-Embedder-Policy: require-corp` (ou `credentialless`) ; vérifier `window.crossOriginIsolated` | MDN SharedArrayBuffer / Window.crossOriginIsolated ; web.dev COOP/COEP | 2026-12-28 | si v0.2 active les threads |
| Threads WASM : Baseline depuis 2024-06-13 (Chrome 74, Firefox 79, Safari 15.2) ; en Rust → nightly + `-Z build-std` + `wasm-bindgen-rayon` + `--target web` | web-features explorer / caniuse wasm-threads ; README wasm-bindgen-rayon ; web.dev webassembly-threads | 2026-12-28 | si v0.2 active les threads |
| API Claude en direct navigateur : header `anthropic-dangerous-direct-browser-access: true` requis ; certaines organisations bloquent les requêtes CORS ; réponse 401 « CORS requests are not allowed » | platform.claude.com/docs → manage-claude/authentication | 2026-12-28 | avant tout ajout de provider Anthropic |
| CORS pour fournisseurs « OpenAI-compatible » | **non vérifié** — dépend du fournisseur | — | à tester par le provider avant publication |
| Quotas et éviction du stockage navigateur (`navigator.storage.persist`, `estimate`) | MDN Storage API (référence comportementale, valeurs variables selon navigateur) | 2026-12-28 | avant release |

**Instruction générique** : toute valeur de ce tableau est **datée**. Avant de l'utiliser dans du code (version d'outil) ou dans une décision (support navigateur, CORS), la **revérifier à la source** et mettre à jour ce tableau + le §13.

---

## 13. Journal des modifications (changelog du document)

| Version | Date | Auteur | Changement |
|---|---|---|---|
| 1.0 | 2026-12-28 | `agent-prompt-architect` (t_793e468b) | Création : §2 arbitrage « blood », §3 stack, §4 architecture, §5 contrats normatifs (ABI v1, 39 syscalls, 7 outils, bus, VFS, CLI, shell), §6 MVP daté/chiffré, §7 risques WASM, §8 sécurité, §9 vérification + CT-01..CT-14, §10 ADR-001..014, §12 sources. |
| 1.0.1 | 2026-12-28 | `agent-prompt-architect` | Corrige la numérotation croisée (§5.9.1, §5.11, §5.8.4) ; aligne les quotas VFS/snapshot (`max_vfs_bytes` 8 Mio, `max_file_bytes` 512 Kio, snapshot ≤ 12 Mio). |
| 1.1.0 | 2026-12-28 | `agent-prompt-architect` | **Revue contradictoire indépendante** (53 constats : 8 bloquants, 37 majeurs, 8 mineurs) traitée : `Capability`/`EffectClass` en serde explicite ; `generation` non incrémentée par `init` ; `fs.synced` sans `slot` + chemins logiques `snapshot`/`meta` ; `AppContext.agent` complété (`configure`, `confirm`) + types TS (AgentState, FsChanged, TermResult…) ; confirmation rendue par la couche `shell/` ; CT-01..CT-14 rendus exécutables (CT-01 `boot_ms`, CT-04 `turns` exacts, CT-06 topic `ui.notify`, CT-07 instance neuve, CT-10 chemins corrigés, CT-11 sorti des fixtures, CT-13 `EQUOTA`) ; `sys.panic` émis par l'hôte, watchdog au tick suivant ; SSE parsé par `agent-runtime` ; `fs.changed.from` ; `ui.open_app.args.maxProperties:0` ; `fs_open.exclusive` ; `fs.write` atomique ; `fs_list.truncated` ; `audit.jsonl` protégé ; `auto_approve` non persisté ; session `main` seule ; CSP avec `connect-src https:` ; Safari `createWritable` + repli worker ; `cpu_us` estimé ; `BootReport.ok/error` + jeu clos de `warnings` ; mapping `LlmErrorCode` → `agent.error.code` ; scores §3.2 et comptages §6 corrigés. |

**Prochains ajouts attendus (par les cartes aval, en additif uniquement)** : fixtures JSON réelles dans `docs/contracts/fixtures/` (t_4bb3ee21) ; `docs/OUTILS.md` (t_0418cf73) ; composants du design system (t_d3b006bc) ; toute déviation constatée en implémentation.


