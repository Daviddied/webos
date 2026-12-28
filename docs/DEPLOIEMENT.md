# Déploiement et en-têtes HTTP

La démo Aurora webOS est un **site statique** : `apps/shell/dist/` après
`./scripts/build.sh` (index.html + `assets/*` + `kernel/webos_wasm.js` +
`kernel/webos_wasm_bg.wasm` + favicon). Aucun serveur d'application, aucune
base de données.

## 1. En-têtes nécessaires

### COOP/COEP — **aucun** en v0.1

ADR-005 : exécution **mono-thread coopérative** (quantum 5 ms, budget tick 8 ms).
Le code n'utilise ni `SharedArrayBuffer`, ni `Atomics.wait`, ni
`postMessage` vers un Worker, ni `WebAssembly.Memory({ shared: true })`.
Vérification :

```bash
grep -rn "SharedArrayBuffer\|crossOriginIsolated\|Atomics\." apps/ crates/ || echo "aucun usage"
```

Conséquence : **pas besoin de `Cross-Origin-Opener-Policy` ni de
`Cross-Origin-Embedder-Policy`**. L'OS démarre sur GitHub Pages, Cloudflare
Pages, Netlify, S3, un `python3 -m http.server` ou `scripts/serve.mjs` sans
configuration.

Si **v0.2** active les threads (cible : tick P95 avec charge CPU lourde), il
faudra, dans cet ordre :

1. `Cross-Origin-Opener-Policy: same-origin`
2. `Cross-Origin-Embedder-Policy: require-corp` (ou `credentialless` si tous les
   sous-chargements sont same-origin)
3. auto-héberger **toutes** les ressources (polices, images, scripts) et vérifier
   `crossOriginIsolated === true` dans la console ;
4. pour le fetch LLM, le fournisseur doit répondre avec `Cross-Origin-Resource-Policy: cross-origin`
   ou passer par un relais same-origin (un `fetch` cross-origin CORS ne suffit
   pas sous COEP `require-corp`) ;
5. GitHub Pages ne permettant pas d'en-têtes personnalisés, basculer sur
   Cloudflare Pages (`_headers`) ou un reverse-proxy.

Le serveur local `apps/shell/scripts/serve.mjs` sert déjà la CSP de production ;
ajouter ces deux lignes à `securityHeaders()` le jour venu.

### CSP (obligatoire dès v0.1)

```
default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https:; img-src 'self' data:; object-src 'none'; base-uri 'none'
```

- `'wasm-unsafe-eval'` : **indispensable** — sans lui, CSP3 bloque
  `WebAssembly.instantiate` et le noyau ne démarre pas (vérifié Chromium 159).
  Ce mot-clé n'autorise que la compilation WASM, pas `eval()` JS.
- `connect-src 'self' https:` : requis pour `http.fetch` vers un LLM
  OpenAI-compatible (`https://api.openai.com`, etc.).
- `img-src 'self' data:` : favicon / icônes inline éventuelles.
- `object-src 'none'; base-uri 'none'` : durcissement.

Elle est appliquée à **deux endroits** (ceinture et bretelles) :

| Support | Mécanisme | Fichier |
|---|---|---|
| Tous (dont GitHub Pages) | `<meta http-equiv="Content-Security-Policy">` injectée au build par le plugin Vite `webos-csp-meta` | `apps/shell/vite.config.ts`, `apps/shell/dist/index.html` |
| Cloudflare Pages / Netlify | en-tête HTTP `Content-Security-Policy` + cache | `apps/shell/public/_headers` |
| Serveur local / preview | en-tête HTTP | `apps/shell/scripts/serve.mjs` (`securityHeaders()`) |

En développement (`npm --prefix apps/shell run dev`), Vite injecte ses styles
inline : `vite.config.ts` assouplit **uniquement** `style-src 'unsafe-inline'`
en mode dev (documenté dans le fichier).

Autres en-têtes recommandés (dans `_headers` et `serve.mjs`) :
`X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`,
`Permissions-Policy: camera=(), microphone=(), geolocation=()`.
MIME : `.wasm` → `application/wasm` (obligatoire pour `streaming` et pour
`WebAssembly.instantiateStreaming`).

## 2. Préchargement et écran de boot

- `index.html` précharge les deux ressources critiques avant l'exécution de
  `main.ts` :
  ```html
  <link rel="modulepreload" href="./kernel/webos_wasm.js" />
  <link rel="preload" href="./kernel/webos_wasm_bg.wasm" as="fetch" type="application/wasm" crossorigin="anonymous" />
  ```
  (le `crossorigin` doit correspondre au mode CORS du `fetch` fait par le glue
  wasm-bindgen ; sans lui, le navigateur télécharge le wasm deux fois).
- **Écran de boot** : `#boot-screen` est visible immédiatement (HTML inline,
  logo + spinner + `#boot-status`), puis masqué par `main.ts` après
  `sys.ready`. Les étapes affichées : « Chargement du noyau… », « Noyau vX —
  initialisation… », « Stockage… », « Boot du noyau… ». En cas d'échec, le
  message d'erreur est affiché dans `#boot-error` (jamais un écran blanc).
- `base: './'` dans `vite.config.ts` : le site fonctionne dans un sous-chemin
  (`https://daviddied.github.io/webos/`), les chemins du noyau sont résolus
  depuis `document.baseURI`.
- Mesure : `apps/shell/scripts/e2e.mjs` vérifie « OS interactif < 5 s » sur
  Chromium headless (mesuré ≈ 0,5 s en local).

## 3. GitHub Pages (déploiement par défaut de la démo)

Le workflow `.github/workflows/ci.yml` (job `deploy`, push sur `main`)
construit le site puis publie `apps/shell/dist` via les actions officielles
(`actions/configure-pages`, `actions/upload-pages-artifact`,
`actions/deploy-pages`). Prérequis, une seule fois par dépôt :

1. Dépôt **public** (Pages gratuit) — ou plan payant pour un dépôt privé.
2. `Settings → Pages → Build and deployment → Source : GitHub Actions`
   (ou en CLI : `gh api -X POST repos/<owner>/<repo>/pages -f build_type=workflow`).
3. Pousser sur `main` ; l'URL publiée est
   `https://<owner>.github.io/<repo>/` (affichée aussi dans l'onglet Actions).

Particularités GitHub Pages :

- **pas d'en-têtes personnalisés** : la CSP de `index.html` (meta) est la
  seule appliquée ; `_headers` est ignoré (inoffensif).
- pas de réécriture SPA : l'app est une page unique (`index.html`), aucun routage
  côté serveur n'est nécessaire.
- `.nojekyll` (dans `public/`) évite tout traitement Jekyll.

Déploiement manuel équivalent :

```bash
./scripts/build.sh
gh api -X PUT repos/{owner}/{repo}/contents/... # ou: npx gh-pages -d apps/shell/dist
```

## 4. Cloudflare Pages (alternative, en-têtes complets)

1. Connecter le dépôt ; build command : `./scripts/setup.sh && ./scripts/build.sh`
   (ou builder en CI puis `wrangler pages deploy apps/shell/dist --project-name webos`).
2. Output directory : `apps/shell/dist`.
3. `_headers` est appliqué tel quel (CSP + cache immutable pour `/assets/*`).
4. Variables d'environnement : aucune clé requise (provider mock par défaut).

## 5. Configuration du provider LLM en production

Aucune clé n'est embarquée dans le build. L'utilisateur saisit sa clé dans
l'assistant → **Réglages** ; elle reste en mémoire (côté `agent-runtime`, jamais
loggée ni snapshottée) et n'est écrite dans `localStorage`
(`webos.llm_key.openai_compat`) qu'avec le consentement explicite prévu au
§8.5. Le fournisseur cible doit autoriser CORS depuis l'origine de la démo,
sinon l'erreur `LLM_CORS` est affichée.
