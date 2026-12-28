# @webos/assistant-drawer — panneau assistant (drawer) v0.1

Composant TypeScript **sans dépendance** du panneau assistant de `webos` (carte
`t_0418cf73`, contrat `ARCHITECTURE.md` §5.10.1 / §5.4 / §5.8.3 / §8.5).

- fil de conversation, **streaming** (`agent.token`), indicateur d'état ;
- **blocs d'outils repliables** `<details>` montrant l'appel (`args`) et le
  résultat (`ok`, `duration_ms`, `bytes`) ;
- bouton **Annuler** (`agent_cancel`, 0x52) ;
- onglet **Journal** : entrées `agent.audit` (miroir du journal d'audit) ;
- réglages provider/modèle/base_url + **clé API masquée**, **avertissement clair**
  et **consentement explicite** avant tout stockage local ;
- aucune écriture HTML dynamique : tout passe par `textContent`.

## Intégration dans le shell (Vite)

```ts
import { createAssistantDrawer } from "@webos/assistant-drawer"; // ou copie de src/
import "./assistant-drawer/styles.css";

// ctx = AppContext du shell (§5.10.1) : ctx.agent implémente configure/send/cancel/confirm/state/on
// (wrappers des syscalls 0x50–0x55 + abonnement bus agent.>, sink="host").
const drawer = createAssistantDrawer(rootElement, ctx, {
  keyStore: shellKeyStore, // voir ci-dessous — le shell possède le stockage (§5.10.1)
  onClose: () => shell.closeDrawer(),
});

// Démarrage : le shell lit settings.json + la clé localStorage et configure la session.
const key = localStorage.getItem("webos.llm_key.openai_compat") ?? "";
drawer.controller.configure({
  provider: settings.agent.provider,       // "mock" | "openai_compat"
  model: settings.agent.model ?? undefined,
  baseUrl: settings.agent.base_url ?? undefined,
  apiKey: key || undefined,
});
```

### Qui fait quoi (contrat §5.10.1 / F-16)

| Sujet | Responsable |
|---|---|
| Fil de conversation, blocs d'outils, streaming, Annuler, Journal, réglages | **drawer** (`createAssistantDrawer`) |
| **Dialogue modal de confirmation** (`agent.confirm.requested` → `agent_confirm` 0x53, refus par défaut clavier) | **shell** — le drawer n'affiche que « confirmation requise » et **n'appelle jamais `agent.confirm`** |
| Stockage de la clé API (`webos.llm_key.<provider>`) | **shell** via un `CredentialStore` injecté (`createLocalStorageKeyStore` fourni) ; jamais dans le VFS/snapshot/events |
| Persistance UI (`session.json`, `settings.json`) | **shell** (`auto_approve` jamais persisté) |

`onConfirmRequested(pending, approve)` existe **uniquement pour la démo**
(`demo.html` joue le rôle du shell) et les tests. Ne pas l'utiliser pour
contourner le dialogue de confirmation en production.

### Clé API (§8.5)

- saisie `type="password"`, jamais réaffichée : seul un masque
  (`••••1234`) est montré ;
- **avertissement obligatoire** affiché dans les réglages :
  « La clé est lisible par tout script exécuté sur cette origine ; utilisez une
  clé dédiée avec quota. » ;
- `controller.configure({ ..., rememberKey: true, consent })` n'écrit dans le
  store que si `consent === true` (sinon erreur claire, rien n'est stocké) ;
- bouton **Oublier la clé** (`controller.forgetKey()`) ;
- la clé transite uniquement via `agent_configure.api_key` (0x50, mémoire
  seulement côté `agent-runtime`).

## API

```ts
createAssistantDrawer(root, ctx, options?) => {
  element,          // <aside class="assistant-drawer">
  controller,       // AssistantController (état pur)
  refresh(),        // re-rend
  unmount(),        // retire le DOM + désabonne
}
```

`AssistantController` (sans DOM, testable en Node) :

| Méthode | Rôle |
|---|---|
| `send(text)` | envoie un message (`agent_send`), refusé si un tour est en cours |
| `cancel()` | annule le tour (`agent_cancel`) |
| `configure({provider, model, baseUrl, apiKey, rememberKey, consent})` | `agent_configure` + stockage clé conditionnel |
| `forgetKey()` | efface la clé stockée |
| `loadAudit()` | charge le journal (`agent_audit`) si le bridge l'expose |
| `toggleTool(itemId)` | replie/déplie un bloc d'outil |
| `handleEvent(topic, payload)` | traitement d'un événement `agent.*` (public pour tests) |
| `onChange(cb)` / `snapshot()` | abonnement + état courant |

Événements consommés : `agent.session.started`, `agent.step`, `agent.token`,
`agent.tool.call`, `agent.tool.result`, `agent.confirm.requested`,
`agent.audit`, `agent.done`, `agent.error` (§5.4).

## Mode mock et démo hors-ligne

- `MockAgentBridge` (`src/mock-bridge.ts`) simule le protocole `agent.*` avec le
  script déterministe du provider `mock` (§5.9) : `crée un fichier notes.md
  avec un plan de projet` → `agent.tool.call fs.write` →
  `agent.confirm.requested` → (confirmation) → `agent.tool.result` +
  `agent.audit` + réponse finale. `latencyMs` optionnel pour l'effet streaming.
- `demo.html` : démo autonome (aucune clé API, aucun réseau). Servir le dossier
  en HTTP puis ouvrir `demo.html` ; `?autotest=1` exécute un scénario de
  19 contrôles dans le navigateur (`window.__DRAWER_TEST_RESULT__`).

```bash
cd apps/assistant-drawer
npm run build        # tsc -> dist/ (dist est committé)
npm test             # node --test test/*.test.mjs (17 tests, mini-DOM sans dépendance)
python3 -m http.server 8798 --bind 127.0.0.1   # puis http://127.0.0.1:8798/demo.html
```

Vérification navigateur (Chromium headless) :

```bash
chromium --headless=new --no-sandbox --disable-gpu --virtual-time-budget=30000 \
  --dump-dom "http://127.0.0.1:8798/demo.html?autotest=1" | grep "RÉSULTAT FINAL"
# attendu : RÉSULTAT FINAL : PASS (19 contrôles)
```

## Tests

- `test/controller.test.mjs` — 10 tests d'état : flux mock (accord/refus),
  streaming, erreurs, audit dédupliqué, consentement clé, masque, oubli,
  repli/dépli, constantes §8.5.
- `test/dom.test.mjs` — 7 tests DOM sur `mini-dom.mjs` (aucun `innerHTML` dans
  le shim → une régression HTML échouerait) : rendu du fil, `<details>`,
  confirmation en attente (rôle shell), annulation, streaming, réglages/clé,
  XSS (`<img onerror>` reste du texte), `unmount`.

## Limites / notes

- `dist/` est généré par TypeScript 6 (`tsc -p tsconfig.json`) et committé pour
  que les tests Node et la démo tournent sans étape de build ; le shell Vite
  peut importer directement `src/` (mêmes fichiers, ESM).
- `assistant-drawer` ne parle jamais au WASM : il consomme `ctx.agent`
  (`AppContext` §5.10.1). Le shell branche `ctx.agent` sur `webos.wasm`
  (syscalls 0x50–0x55) et sur le bus (`agent.>`).
- L'avertissement de clé et le consentement ne remplacent pas la CSP :
  `connect-src 'self' https:` est requise pour le fetch LLM (§7.2.2).
