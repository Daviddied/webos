# Ajouter une application au shell

Le shell Aurora (`apps/shell`) charge un **registre fermé** de 6 applications
déclarées dans `src/main.ts`. Une app ne parle jamais au WASM directement : elle
reçoit un `AppContext` (§5.10.1 de [`ARCHITECTURE.md`](../ARCHITECTURE.md)) qui
expose `fs`, `term`, `agent`, `ui` et `theme`.

Temps estimé : 15 minutes. Aucun changement de noyau requis pour une app
« pure UI + VFS + CLI ».

---

## 1. Déclarer l'identifiant

`apps/shell/src/bridge/contract.ts` — union `AppId` (jeu clos, toute évolution
est tracée comme extension additive du contrat) :

```ts
export type AppId = 'terminal' | 'files' | 'editor' | 'calc' | 'settings' | 'assistant' | 'horloge';
```

## 2. Choisir une icône

`apps/shell/src/chrome/icons.ts` — ajouter un tracé SVG dans le registre
`ICONS` sous la clé utilisée par `AppDefinition.icon` :

```ts
horloge: '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>',
```

## 3. Écrire l'application

Créer `apps/shell/src/apps/horloge.ts` :

```ts
import type { AppContext, AppDefinition } from '../bridge/contract';

export const horlogeApp: AppDefinition = {
  id: 'horloge',
  title: 'Horloge',
  icon: 'horloge',
  singleton: true,              // une seule fenêtre ; reclic = focaliser
  presentation: 'window',       // 'drawer' réservé à l'assistant
  defaultSize: { w: 360, h: 240 },
  minSize: { w: 240, h: 160 },

  // mount() retourne unmount(), obligatoirement idempotent.
  mount(root: HTMLElement, ctx: AppContext): () => void {
    root.classList.add('app', 'app--horloge');

    const heure = document.createElement('div');
    heure.className = 'horloge__heure';
    const lire = (): void => {
      heure.textContent = new Date().toLocaleTimeString('fr-FR');
    };
    lire();
    const timer = window.setInterval(lire, 1000);

    // Exemple VFS + notification par le bus (§5.10.1 : jamais de raccourci interne) :
    const bouton = document.createElement('button');
    bouton.type = 'button';
    bouton.className = 'ds-btn ds-btn--primary';
    bouton.textContent = 'Noter l\'heure dans notes.md';
    bouton.addEventListener('click', async () => {
      try {
        const ancien = await ctx.fs.readText('/home/user/notes.md').catch(() => '');
        const ligne = `- ${new Date().toISOString()}\n`;
        await ctx.fs.writeText('/home/user/notes.md', ancien + ligne);
        ctx.ui.notify({ level: 'info', title: 'Horloge', body: 'Heure ajoutée à notes.md' });
      } catch (e) {
        ctx.ui.notify({ level: 'error', title: 'Horloge', body: (e as Error).message });
      }
    });

    root.append(heure, bouton);

    return () => {
      window.clearInterval(timer);
      root.replaceChildren();
    };
  },
};
```

Règles à respecter (vérifiées par revue et tests) :

- **Aucun `innerHTML`** : toute donnée dynamique passe par `textContent`
  (règle de sécurité UI §5.10.1).
- **Pas de `localStorage`**, pas d'accès direct au WASM ni à l'ABI L0 : tout
  passe par `ctx.fs`, `ctx.term`, `ctx.agent`, `ctx.ui`.
- `unmount()` retire les listeners, timers et enfants DOM ; il peut être appelé
  deux fois.
- Les tokens de style viennent de `src/styles/tokens.css` (`--color-*`,
  `--space-*`) : pas de couleurs codées en dur, thème clair/sombre respecté.

## 4. Enregistrer l'application

`apps/shell/src/main.ts` :

```ts
import { horlogeApp } from './apps/horloge';

const REGISTRY: AppDefinition[] = [
  terminalApp, filesApp, editorApp, calcApp, settingsApp, assistantApp, horlogeApp,
];
```

Le menu démarrer, le dock, la restauration de session (`session.json`) et
`ctx.ui.open('horloge')` fonctionnent automatiquement (le registre est
`singleton`-aware). Si vous ajoutez des styles, créez
`apps/shell/src/styles/horloge.css` et importez-le dans `src/main.ts` avant les
autres feuilles.

## 5. Vérifier

```bash
cd webos
npm --prefix apps/shell run typecheck        # tsc --noEmit (noUnusedLocals strict)
./scripts/build.sh                           # wasm + shell + budgets §6.4
npm --prefix apps/shell run e2e              # E2E headless de référence
```

Ajouter une vérification dans `apps/shell/scripts/e2e.mjs` (ou un test dédié) :
ouvrir l'app via `window.__webos.open('horloge')`, vérifier que la fenêtre
apparaît, que les interactions écrivent dans le VFS et que
`window.__webos.host.readTextFile('/home/user/notes.md')` reflète le résultat.

**Budget** : le bundle shell (JS+CSS gzip) est plafonné à 250 Kio (échec
> 400 Kio, `scripts/budget.mjs`). Une app de ~100 lignes coûte ~1–2 Kio gzip.

## 6. Si l'app a besoin d'une capacité noyau absente

Ne contournez pas : ajoutez un syscall ou un hostcall selon la procédure §5.11
(extension additive → PR sur `crates/sys-api/src/sysnum.rs` + `crates/kernel`,
mise à jour de `docs/contracts/abi-v1.json`, du wrapper `apps/shell/src/bridge/syscalls.ts`,
de `AppContext` dans `contract.ts`/`context.ts`, et des tests des deux côtés).
Un **break** d'ABI exige `ABI_VERSION = 2` et un ADR.

## 7. Checklist PR

- [ ] `AppId` + icône + app + `REGISTRY` mis à jour
- [ ] `npm --prefix apps/shell run typecheck` et `build` verts
- [ ] `node scripts/budget.mjs` vert
- [ ] parcours ajouté à `e2e.mjs` (ou test vitest)
- [ ] capture d'écran dans `docs/screenshots/` si l'app est visible dans la démo
- [ ] aucune écriture `innerHTML`, aucun `localStorage`
