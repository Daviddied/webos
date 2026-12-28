# OUTILS.md — outils, runtime d'agent, confirmation et audit (`webos` v0.1)

> Référence normative : `ARCHITECTURE.md` v1.1 §5.8–5.9, §5.4, §5.6 (0x50–0x55), §5.7.2, §8.
> Implémentation : `crates/agent-runtime` (lib Rust testable en natif, agrégée dans
> `crates/webos-wasm` au boot). En cas de divergence entre ce document et §5,
> **§5 gagne** — les écarts constatés sont listés en fin de document (§13).

---

## 1. Vue d'ensemble

L'agent est une tâche coopérative du noyau (`kind = "agent.session"`, nom
`agent.main`, pid alloué au premier `agent_configure`) qui possède les
capacités `fs.read`, `fs.write`, `term.exec`, `ui.control`, `net.llm`.
**Tous ses effets passent par les syscalls du noyau** avec l'origine de cette
tâche (`Kernel::syscall_as(pid, nr, args)`) : aucun accès direct au VFS, au
bus ou au réseau.

```
utilisateur ─▶ agent_send (0x51) ─▶ inbox (enveloppe agent.user_message)
                                        │
                              agent-runtime (on_tick)
                                        │  construit LlmRequest (historique + 7 outils)
                                        ▼
                                LlmProvider (mock | openai_compat)
                                        │  Delta / ToolCalls / Done / Error
                                        ▼
                       registre d'outils ─▶ validation JSON Schema
                                        │
                    ┌───────────────────┼────────────────────────┐
             ReadOnly / UiControl   Mutating / Network      auto_approve
             (immédiat, quota UI)        │                       │
                                     agent.confirm.requested    │
                                     (attente agent_confirm)    │
                                        │ approved                │
                                        ▼                         ▼
                                  Tool::call ─▶ syscalls noyau (fs_*, term_exec, bus_publish, sys_uptime)
                                        │
                          agent.tool.result + agent.audit + Tool message
                                        │
                                        ▼  boucle jusqu'à réponse sans outil
                              agent.done { reason: final | max_turns | cancelled | error }
```

### 1.1 Registre des 7 outils (§5.8.1)

| Outil | Effet | Capacités | Confirmation | Quota | Implémentation |
|---|---|---|---|---|---|
| `fs.read` | `read_only` | `fs.read` | non | — | `fs_open` + `fs_read` (boucle, 64 Kio max) + `fs_close` |
| `fs.write` | `mutating` | `fs.write` | **oui** | — | `fs_open` (`create`/`truncate`/`exclusive` selon `mode`) + `fs_write` + `fs_close` |
| `fs.list` | `read_only` | `fs.read` | non | — | `fs_list` BFS sur `depth` niveaux, ≤ 500 entrées |
| `term.exec` | `mutating` | `fs.read`, `fs.write`, `term.exec` | **oui** | — | `term_exec` (CLI noyau, 14 commandes) |
| `ui.notify` | `ui_control` | `ui.control` | non | 5 / min | `bus_publish ui.notify` (`source:"agent"`) |
| `ui.open_app` | `ui_control` | `ui.control` | non | 3 / min | `bus_publish ui.open_app` |
| `sys.uptime` | `read_only` | — | non | — | `sys_uptime` |

Ordre du registre = ordre du tableau (stable, exposé tel quel au modèle via
`tools[]`). Tous les schémas sont des objets **fermés**
(`additionalProperties: false`) validés par le sous-ensemble §5.9.1
(`type`, `required`, `properties`, `additionalProperties`, `enum`,
`minLength`, `maxLength`, `minimum`, `maximum`, `items`, `maxProperties`).

---

## 2. Schémas et contrats des outils

Convention : chaque outil retourne dans `ToolResult.content` une **chaîne JSON**
(pour le LLM) de forme `{ "ok": true, ... }` ou
`{ "ok": false, "error": { "code", "message" } }`. En cas d'échec,
`ToolResult.ok = false` et `ToolResult.error` porte `{ code, message }`.

### 2.1 `fs.read` — lecture d'un fichier (`read_only`)

**Schéma des arguments**

```json
{
  "type": "object",
  "additionalProperties": false,
  "required": ["path"],
  "properties": {
    "path": { "type": "string", "maxLength": 256, "description": "Chemin absolu, ex. /home/user/notes.md" }
  }
}
```

**Retour (`content`)** — `{ "ok": true, "content": string, "bytes": number, "truncated": boolean }`
— contenu max **64 Kio** (65 536 octets) ; au-delà, `content` est tronqué et
suffixé `\n…[tronqué]`, `truncated: true`, `output_truncated: true`.

**Exemple**

```json
{ "path": "/home/user/README.md" }
```

```json
{ "ok": true, "content": "# webos\n\nBienvenue…", "bytes": 96, "truncated": false }
```

**Erreurs** : `TOOL_FAILED` avec préfixe Errno noyau (`ENOENT: chemin inconnu: …`,
`EINVAL` chemin relatif, `EISDIR`, `EACCES`, `ENAMETOOLONG`).

---

### 2.2 `fs.write` — écriture d'un fichier (`mutating`, confirmation obligatoire)

**Schéma des arguments**

```json
{
  "type": "object",
  "additionalProperties": false,
  "required": ["path", "content"],
  "properties": {
    "path": { "type": "string", "maxLength": 256 },
    "content": { "type": "string", "maxLength": 65536 },
    "mode": { "type": "string", "enum": ["overwrite", "create", "append"], "default": "overwrite" }
  }
}
```

| `mode` | Syscalls | Comportement |
|---|---|---|
| `overwrite` (défaut) | `fs_open {write:true, create:true, truncate:true}` + `fs_write` | remplace le contenu, crée si absent |
| `create` | `fs_open {write:true, create:true, exclusive:true}` + `fs_write` | échoue `TOOL_FAILED EEXIST` si le fichier existe |
| `append` | `fs_open {write:true, create:true}` + `fs_write` | ajoute à la fin (crée si absent) |

**Retour** — `{ "ok": true, "path": string, "bytes_written": number, "created": boolean }`

**Exemple**

```json
{ "path": "/home/user/notes.md", "content": "# notes.md\n\nun plan de projet\n", "mode": "overwrite" }
```

```json
{ "ok": true, "path": "/home/user/notes.md", "bytes_written": 30, "created": true }
```

**Garde-fous**
- `mutating` → `agent.confirm.requested` puis attente de `agent_confirm`
  (timeout 120 s = refus) sauf `auto_approve:["mutating"]`.
- `/system/**` → `TOOL_FAILED EACCES` **même si confirmé** (protection noyau,
  capacité `fs.admin` absente / règle §5.7.2).
- `/var/log/agent/**` → `EACCES` (journal d'audit protégé).
- Confirmation : aperçu = `path`, `mode`, `bytes`, 512 premiers caractères.

---

### 2.3 `fs.list` — listage d'un dossier (`read_only`)

**Schéma des arguments**

```json
{
  "type": "object",
  "additionalProperties": false,
  "required": ["path"],
  "properties": {
    "path": { "type": "string", "maxLength": 256 },
    "depth": { "type": "integer", "minimum": 1, "maximum": 3, "default": 1 }
  }
}
```

**Retour** — `{ "ok": true, "entries": [{ "name", "path", "kind": "file"|"dir", "size" }], "count": number, "truncated": boolean }`
— BFS niveau par niveau, **≤ 500 entrées cumulées**, `truncated: true` au-delà.

**Exemple**

```json
{ "path": "/home/user", "depth": 1 }
```

```json
{ "ok": true, "entries": [{ "name": "README.md", "path": "/home/user/README.md", "kind": "file", "size": 96 }], "count": 1, "truncated": false }
```

**Erreurs** : `TOOL_FAILED` (`ENOENT`, `ENOTDIR`, `EINVAL`).

---

### 2.4 `term.exec` — CLI du noyau (`mutating`, confirmation obligatoire)

**Schéma des arguments**

```json
{
  "type": "object",
  "additionalProperties": false,
  "required": ["command"],
  "properties": {
    "command": { "type": "string", "minLength": 1, "maxLength": 4096 },
    "cwd": { "type": "string", "maxLength": 256, "default": "/home/user" }
  }
}
```

**Retour** — `{ "ok": true, "stdout": string, "stderr": string, "exit_code": number, "cwd": string }`
— une erreur de commande (usage, `ENOENT`, capacité) est rendue **dans `data`**
avec `ok: true` et `exit_code ∈ {1,2,3}` (stderr préfixé `erreur: <Errno>: `).
`ok: false` uniquement si le syscall `term_exec` échoue (capacité, cwd inconnu).

**Commandes v1** : `help`, `ls`, `cd`, `pwd`, `cat`, `echo` (+ `>`/`>>`),
`mkdir`, `touch`, `rm`, `ps`, `kill`, `uptime`, `df`, `tree`.

**Exemple**

```json
{ "command": "echo hello > out.txt", "cwd": "/home/user" }
```

```json
{ "ok": true, "stdout": "", "stderr": "", "exit_code": 0, "cwd": "/home/user" }
```

**Limites de l'agent** : la tâche `agent.session` n'a pas `fs.admin` →
`mkdir`/`rm` renvoient `exit_code = 3`, `stderr:"erreur: EACCES: …"`, et la
redirection `>` hors `/home/user` est refusée de la même façon. **Aucune
suppression n'est possible via l'agent en v1.**

---

### 2.5 `ui.notify` — notification UI (`ui_control`, quota 5/min)

**Schéma des arguments**

```json
{
  "type": "object",
  "additionalProperties": false,
  "required": ["level", "title"],
  "properties": {
    "level": { "type": "string", "enum": ["info", "warn", "error"] },
    "title": { "type": "string", "maxLength": 80 },
    "body": { "type": "string", "maxLength": 400 }
  }
}
```

**Effet** : `bus_publish { topic: "ui.notify", payload: { level, title, body?, source: "agent" } }`
(livré aux abonnés `ui.notify`, ex. le centre de notifications du shell).

**Retour** — `{ "ok": true, "delivered": true }`. Au-delà de 5 appels par
minute : `TOOL_DENIED` (`rate_limited`).

---

### 2.6 `ui.open_app` — ouverture/focus d'une app (`ui_control`, quota 3/min)

**Schéma des arguments**

```json
{
  "type": "object",
  "additionalProperties": false,
  "required": ["app"],
  "properties": {
    "app": { "type": "string", "enum": ["terminal", "files", "editor", "calc", "settings", "assistant"] },
    "args": { "type": "object", "maxProperties": 0, "description": "Réservé v2 — doit être {} en v1" }
  }
}
```

**Effet** : `bus_publish { topic: "ui.open_app", payload: { app, args: {} } }`.

**Retour** — `{ "ok": true, "opened": true }`. Au-delà de 3/min : `TOOL_DENIED`.

---

### 2.7 `sys.uptime` — horloge du noyau (`read_only`)

**Schéma des arguments**

```json
{ "type": "object", "additionalProperties": false, "properties": {} }
```

**Retour** — `{ "ok": true, "uptime_ms": number, "wall_ms": number, "generation": number }`
(syscall `sys_uptime` 0x40).

---

## 3. Erreurs d'outils (§5.8.2)

| `error.code` | Sens |
|---|---|
| `TOOL_NOT_FOUND` | nom d'outil inconnu (message → le modèle réessaie) |
| `TOOL_BAD_ARGS` | JSON invalide ou échec de validation JSON Schema (le message nomme le champ) |
| `TOOL_DENIED` | refus utilisateur, timeout de confirmation (120 s) ou quota `rate_limited` |
| `TOOL_TIMEOUT` | exécution > `timeout_tool_ms` (défaut 2 000 ms) |
| `TOOL_FAILED` | erreur noyau : `message` préfixé du nom d'Errno (`ENOENT: …`, `EACCES: …`) |
| `TOOL_CANCELLED` | session annulée pendant l'attente de confirmation |

Après un `TOOL_BAD_ARGS`/`TOOL_NOT_FOUND`, le message d'erreur est renvoyé au
modèle dans un message `Tool` ; **2 échecs de validation consécutifs** →
`agent.error { code: "BAD_TOOL_CALL" }` + `agent.done { reason: "error" }`.
Un appel valide remet le compteur à zéro.

---

## 4. Confirmation humaine (§5.8.3, §8.3)

- `read_only` → immédiat, décision d'audit `auto`.
- `ui_control` → immédiat, quotas : **5 `ui.notify`/min**, **3 `ui.open_app`/min**
  par session (fenêtre glissante sur `uptime_ms`). Au-delà : `TOOL_DENIED`
  (`rate_limited`), décision d'audit `denied`.
- `mutating` / `network` → **`agent.confirm.requested { session, call_id, tool, args, effect }`**
  puis état `awaiting_confirm`. Le dialogue modal est rendu par le **shell**
  (couche hôte, au-dessus des apps) ; lui seul appelle `agent_confirm { call_id, approved }`
  (0x53). Une confirmation autorise **un seul appel** et est consommée une fois
  (second `agent_confirm` → `ENOENT`).
  - timeout **120 s** sans réponse → refus automatique, décision `timeout`,
    erreur `TOOL_DENIED`.
  - `auto_approve` (dans `agent_configure`) : valeurs admises `"mutating"`,
    `"network"`, `"ui_control"` ; toute autre valeur (`"read_only"`, inconnue) →
    `EINVAL`. **Non persisté** (session uniquement ; jamais relu de `settings.json`).
  - refus → décision `denied`, erreur `TOOL_DENIED`, fichier inchangé.
- `agent.tool.call` est émis **avant** la demande de confirmation (bloc outil
  du drawer, visible même refusé) ; `agent.tool.result` suit l'exécution ou le refus.
- Annulation (`agent_cancel` 0x52) : pendant `awaiting_confirm` → `TOOL_CANCELLED`,
  audit `denied` ; pendant `thinking` (hostcall `http.fetch` en vol) → la
  réponse tardive est ignorée ; effet en **≤ 1 tick**.

---

## 5. Journal d'audit (§5.8.4, §8.4)

Écrit dans `/var/log/agent/audit.jsonl` via le **canal d'audit interne du noyau**
(`Kernel::audit_append`), **jamais** par `fs_write` : le chemin reste protégé
(`EACCES` en écriture/troncature, `EPERM` en suppression, même pour l'hôte).
Chaque entrée est aussi émise sur le bus (`agent.audit`) et exposée par
`agent_audit { limit?, since_seq? }` (0x55, 50 dernières par défaut, max 500).

```json
{ "seq": 7, "ts_ms": 1798490005000, "session": "main", "turn": 2,
  "tool": "fs.write", "args_digest": "sha256:9f2c…", "effect": "mutating",
  "decision": "confirmed", "ok": true, "duration_ms": 4, "error": null,
  "summary": { "path": "/home/user/notes.md", "bytes": 30 } }
```

- `decision` ∈ `auto` | `confirmed` | `denied` | `timeout` | `error`.
- `args_digest` = `sha256:<hex>` (SHA-256 pur Rust, sans dépendance) du **JSON
  canonique** des arguments (clés triées, sans espaces). Pour des arguments
  non-JSON, digest de la chaîne brute.
- **Les valeurs des arguments ne sont jamais stockées** : `summary` ne contient
  que des champs whitelistés — `path` (+ `bytes`), `app`, `command[:80]`,
  `exit_code`.
- Rétention : **500 entrées max**, rotation en conservant les **250 dernières**.
- Toute tentative (y compris refus, timeout, erreur de validation) produit une entrée.

---

## 6. Runtime d'agent (§5.9)

### 6.1 États et événements

États (`agent_state` 0x54) : `idle`, `thinking`, `tool_pending`,
`awaiting_confirm`, `running_tool`. Réponse : `{ state, turn, pending? }`
avec `pending = { call_id, tool, args, effect }` pendant `awaiting_confirm`.

Événements (topics `agent.*`, livrés aux abonnés `sink="host"` — le shell
s'abonne à `agent.>`) :

| Topic | Payload | Moment |
|---|---|---|
| `agent.session.started` | `{ session, provider, model }` | `agent_configure` |
| `agent.step` | `{ session, turn }` | début de chaque itération LLM (turn 1..) |
| `agent.token` | `{ session, delta }` | streaming (deltas texte) |
| `agent.tool.call` | `{ session, call_id, tool, args }` | appel d'outil reçu (avant validation/confirmation) |
| `agent.tool.result` | `{ session, call_id, tool, ok, duration_ms, bytes }` | après exécution/refus |
| `agent.confirm.requested` | `{ session, call_id, tool, args, effect }` | avant action `mutating`/`network` |
| `agent.audit` | `AuditEntry` | chaque tentative d'outil |
| `agent.done` | `{ session, reason, turns }` | fin de tour (`final`, `max_turns`, `cancelled`, `error`) |
| `agent.error` | `{ session, code, message }` | erreur LLM, `BAD_TOOL_CALL`, budget |

`call_id` (numérique, monotone par session) est partagé entre `agent.tool.call`,
`agent.tool.result`, `agent.confirm.requested` et `agent_confirm` ;
`agent.tool.call` / `agent.tool.result` utilisent le même identifiant pour la
corrélation UI. L'identifiant `id` du `ToolCall` du modèle reste interne
(corrélation OpenAI `tool_call_id`).

### 6.2 Budgets par défaut (§5.9)

| Limite | Défaut | Bornes `agent_configure.limits` |
|---|---|---|
| `max_turns` | 12 | 1..=64 |
| `max_tool_calls` (par tour utilisateur) | 24 | 1..=128 |
| `max_context_tokens` (estimation `caractères / 4`) | 32 000 | 256..=1 000 000 |
| `max_output_tokens` (`max_tokens`) | 2 048 | 1..=32 768 |
| `timeout_llm_ms` | 30 000 | 100..=600 000 |
| `timeout_tool_ms` | 2 000 | 100..=60 000 |
| `max_consecutive_errors` | 3 | 1..=10 |

Hors bornes ou type invalide → `EINVAL`. Dépassement :
- `max_turns` → `agent.error { code: "MAX_TURNS" }` + `agent.done { reason: "max_turns" }`.
- `max_tool_calls` → `agent.error { code: "MAX_TOOL_CALLS" }` + `agent.done { reason: "max_turns" }`.
  *(codes additifs documentés ici — §5.9 ne liste que les codes LLM et `BAD_TOOL_CALL`).*

Troncature du contexte (avant chaque requête) : si l'estimation dépasse
`max_context_tokens`, les messages `Tool` les plus anciens voient leur contenu
remplacé par `[sortie tronquée]`, puis les paires assistant(tool_calls)/tool
les plus anciennes sont supprimées. Le message `System` et le dernier `User`
sont **jamais** supprimés.

### 6.3 Récupération d'erreur

- Message d'outil invalide (JSON ou schéma) → erreur `TOOL_BAD_ARGS` renvoyée
  au modèle ; 2 échecs consécutifs → `agent.error { code: "BAD_TOOL_CALL" }` +
  `agent.done { reason: "error" }`.
- HTTP 429 → `agent.error { code: "LLM_RATE_LIMITED" }`, **1 retry après 2 s**
  (même tour, ne consomme pas de `turn`), puis erreur définitive si nouvel échec.
- Autre HTTP non-200 → `agent.error { code: "LLM_HTTP_<status>" }` + `agent.done { reason: "error" }`.
- `http.fetch` en `EIO` (réseau/CORS) → `LLM_CORS` ; `ETIMEDOUT` → `LLM_TIMEOUT` ;
  corps vide/illisible → `LLM_BAD_RESPONSE` ; clé absente → `LLM_NOT_CONFIGURED`.
- Timeout de garde LLM (`timeout_llm_ms`) → `LLM_TIMEOUT` + `agent.done { reason: "error" }` ;
  toute réponse tardive est ignorée.
- `agent_send` pendant un tour → `EAGAIN` ; `agent_configure` pendant un tour → `EBUSY`.

### 6.4 Providers

#### `mock` (défaut, zéro réseau, script §5.9)

- Tour 1 (`User`) : si le texte contient « crée » / « créer » / « cree » et un
  nom de fichier `([\w./-]+\.md)` → émet `ToolCalls [fs.write { path:
  "/home/user/<nom>", content: "# <nom>\n\n<détail>\n", mode: "overwrite" }]`.
  `<détail>` = texte après « avec » / « contenant » / « with » s'il existe,
  sinon le texte complet. Ex. « crée un fichier notes.md avec un plan de
  projet » → `notes.md` avec `# notes.md\n\nun plan de projet\n`.
  Le texte assistant associé (`Je vais créer le fichier …`) est streamé en deltas.
- Sinon → texte fixe (`MOCK_FIXED_REPLY`), aucun outil.
- Tour suivant (`Tool`) → résumé final des résultats (`C'est fait — fs.write :
  /home/user/notes.md (30 octets).`), `Done`, aucun `ToolCall`.
- Déterministe (aucun réseau, aucune clé) : utilisé par la CI et la démo hors-ligne.

#### `openai_compat`

- Requête : `POST {base_url}/chat/completions` (défaut `https://api.openai.com/v1`),
  en-têtes `Authorization: Bearer <api_key>`, `Content-Type: application/json`,
  `Accept: text/event-stream` ; corps `{ model, messages, stream: true,
  max_tokens, tools:[{type:"function", function:{name, description, parameters}}] }`.
- Exécutée par l'hôte via **`http.fetch`** (`stream: true`) ; `agent-runtime` ne
  fait que construire le JSON et parser les octets SSE (`progress_hostcall
  {chunk_b64}`) puis le corps final. Un corps non-SSE (`body_b64` JSON complet)
  est aussi accepté (fallback non stream).
- Deltas texte → `agent.token` ; `tool_calls` fragmentés accumulés par `index`
  → `ToolCalls` en fin de flux ; `usage` si fourni (sinon estimé).
- **Clé API** : en mémoire seulement (`agent_configure.api_key`), jamais dans le
  VFS, le snapshot, les logs, les événements, l'audit ou une erreur ; `Debug`
  masqué. Le shell la garde dans `localStorage` (`webos.llm_key.<provider>`)
  après consentement explicite et la repasse à chaque boot.

### 6.5 Syscalls 0x50–0x55

| nr | nom | Comportement |
|---|---|---|
| `0x50` | `agent_configure` | `session` doit valoir `"main"` (sinon `ENOTSUP`) ; `provider` `mock`/`openai_compat` (sinon `ENOTSUP`) ; spawne `agent.session` (caps par défaut) ; `{ ok: true, pid }` |
| `0x51` | `agent_send` | dépose `agent.user_message { text }` dans l'inbox (≤ 8 Kio sinon `E2BIG`) ; `EAGAIN` si tour en cours ; `{ accepted: true }` |
| `0x52` | `agent_cancel` | demande d'annulation (≤ 1 tick) ; `{}` ; `ENOENT` si session inconnue |
| `0x53` | `agent_confirm` | `{ call_id, approved }` ; `ENOENT` si appel inconnu/expiré/déjà consommé |
| `0x54` | `agent_state` | `{ state, turn, pending? }` ; `ENOENT` si session inconnue |
| `0x55` | `agent_audit` | `{ entries: AuditEntry[] }` (défaut 50, `limit` 1..=500 sinon `EINVAL`, `since_seq` exclusif) |

### 6.6 Extensions additives du noyau (pour l'agrégation)

Ajoutées à `crates/kernel` (aucun changement de contrat §5, additif) :
- `Kernel::agent_event(topic, payload)` — publication des topics `agent.*`
  réservée au backend (livrée aux abonnés, même sémantique que `bus_publish`).
- `Kernel::audit_append(line)` / `Kernel::audit_lines()` — canal d'audit interne
  (append + rotation 500 → 250, `mark_dirty`).
- `complete_hostcall` route aussi les **échecs** `http.fetch` vers le backend
  (`on_hostcall_complete` avec `{ error: { code, message } }`).
- `MockHost::handle_hostcall` rendu public (harnais de test streaming).

---

## 7. Intégration UI (drawer assistant)

Le composant livré est `apps/assistant-drawer/` (TypeScript, sans dépendance,
consommable par le shell Vite — voir son `README.md`). Il suit le contrat
`AppContext` §5.10.1 : il n'appelle jamais le WASM directement, ne stocke rien
en `localStorage` sauf via l'adaptateur de clé, et rend toute donnée via
`textContent` (jamais `innerHTML`).

- `createAssistantDrawer(root, ctx, options)` monte le panneau : fil de
  conversation, blocs d'outils repliables (`<details>` : appel + résultat),
  indicateur de streaming, bouton **Annuler** (`ctx.agent.cancel('main')`),
  onglet **Journal** (audit), réglages provider/modèle/base_url + clé API
  masquée avec avertissement + « Oublier la clé ».
- Le **dialogue de confirmation** (`agent.confirm.requested` → `agent.confirm`)
  appartient au shell : le drawer affiche seulement l'état
  « confirmation en attente » (et ne peut pas approuver).
- En mode mock sans noyau : `MockAgentBridge` simule le protocole d'événements
  pour la démo/test UI (`demo.html`).

---

## 8. Ajouter un outil

1. Créer une struct dans `crates/agent-runtime/src/tools.rs` et implémenter
   `Tool` : `name`, `description`, `schema` (`additionalProperties:false`),
   `effect`, `call` (+ `required_caps`, `rate_limit`, `summarize`, `preview`).
2. Ajouter l'outil dans `ToolRegistry::v1()` à l'ordre souhaité.
3. Le handler passe **exclusivement** par `ToolCtx::sys(nr, args)` (syscalls
   avec l'origine de la tâche `agent.session`).
4. Documenter ici : schéma, retour, erreurs, exemple, résumé d'audit whitelisté.
5. Ajouter un test dans `crates/agent-runtime/tests/runtime.rs` (happy path +
   cas d'erreur + entrée d'audit). Les effets `mutating`/`network` héritent
   automatiquement de la confirmation.
6. Toute évolution de contrat §5.8 suit la procédure §5.11 (commentaire sur
   `t_793e468b`, §5 + `abi-v1.json` + fixtures dans le même changement).

---

## 9. Vérification

```bash
cd webos
cargo test --workspace              # 12 unit + 29 intégration agent-runtime, 10 kernel, 9 sys-api
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
bash scripts/ci.sh                  # tests + wasm-pack release + budgets (412 Ko brut / 168 Ko gzip)
```

- Harnais navigateur (WASM réel, sans clé API) : `crates/webos-wasm/agent-harness.html`
  → boot → `agent_configure mock` → refus (fichier absent, audit `denied`) →
  autorisation (fichier créé dans le VFS, audit `confirmed`) → `RÉSULTAT FINAL : PASS`.
- Critère d'acceptation « crée un fichier notes.md avec un plan de projet » :
  couvert par `tests/runtime.rs::mock_prompt_creates_notes_md_after_confirmation`
  et par le harnais navigateur.

---

## 10. Écarts constatés (contre-lecture §5)

Constatés lors de l'intégration, corrigés dans ce workspace (additif / bug
fix conforme à §5) — à reporter sur `t_793e468b` / `t_4bb3ee21` :

1. `channel_send`/`channel_recv` (kernel) attendent `{ channel, kind, payload, to }`
   au lieu du `{ ch, msg }` de §5.6 ; le runtime utilise les noms réels du noyau.
2. `vfs.write` et `vfs.truncate` ne vérifiaient pas la protection
   `/var/log/agent` → ajouté (`EACCES`) : sans cela, `fs_open{write,truncate}`
   permettait de réécrire le journal d'audit (§5.7.2, §5.8.4).
3. `cli.rs` `mkdir`/`rm` remontaient l'absence de capacité `fs.admin` en erreur
   de syscall (`ok:false`) au lieu de `data.exit_code = 3` (§5.6/§5.8.3) → corrigé.
4. Clippy `-D warnings` bloquait sur 2 avertissements préexistants dans `kernel`
   (`unnecessary_filter_map` dans `scheduler.rs`, `double_must_use` sur
   `vfs::normalize`) + un `>= 0` inutile dans `tests/integration.rs` → corrigés.
5. Le noyau ne routait pas les échecs `http.fetch` vers le backend d'agent →
   ajouté dans `complete_with_call_error` (`LLM_CORS`/`LLM_TIMEOUT`).
6. `init` reçoit le pid 2 (et non 1) dans l'implémentation du scheduler ; le
   runtime ne dépend pas de cette valeur (aucun changement).
