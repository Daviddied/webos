# SPEC-COMPONENTS — Aurora Shell

Spécification des composants du shell desktop, prête à être convertie en composants d'implémentation (React/TS recommandé, mais les classes CSS sont framework-agnostic).

**Livrables associés** : `css/tokens.css` (tokens), `css/base.css` (kit de composants), `mockups/*.html` (références visuelles), `exports/*.png` (rendus), `a11y/contrast-report.md` (contrastes AA vérifiés).

---

## 1. Conventions

| Règle | Détail |
|---|---|
| Nommage | BEM-ish, préfixe `ds-` (ex. `ds-window__titlebar`, `ds-btn--primary`). Toute nouvelle classe suit ce schéma. |
| Couleurs | Jamais de valeur en dur : uniquement `var(--color-*)` de `tokens.css`. Thème via `data-theme="dark|light"` sur `<html>`. |
| Espacement | Multiples de 4 px via `var(--space-N)`. |
| États | Pseudo-classes en production (`:hover`, `:focus-visible`, `:active`, `[disabled]`). L'attribut `[data-state="hover|active|focus"]` n'existe que pour figer un état dans la doc/showcase. |
| Motion | Durées et courbes via `var(--duration-*)` / `var(--ease-*)`. Toute animation respecte `prefers-reduced-motion` (bloc déjà présent dans `base.css`). |
| Z-index | Uniquement via `var(--z-*)` (base 0, sticky 100, fenêtre focalisée 500, drawer 800, modal 900, dock 1000, overlays 1100, tooltip 1200). |
| Icônes | SVG inline, `stroke="currentColor"`, 24×24 viewBox, stroke-width 2. Tailles : 12/14/16/18/22 px. |

### Accessibilité — socle global (exigé de tous les composants)

1. **Focus visible** : `:focus-visible { outline: 2px solid var(--color-focus-ring); outline-offset: 2px; }` (déjà global dans `base.css`). Les inputs utilisent en plus `box-shadow: var(--shadow-focus)`. Le focus n'est jamais supprimé, même à la souris (seul `:focus` non-visible est neutralisé).
2. **Contrastes** : tous les pairs de couleurs du système passent AA (texte ≥ 4.5:1, UI/grand texte ≥ 3:1) — preuve : `a11y/contrast-report.md`, régénéré par `a11y/gen_contrast_report.py`.
3. **Navigation clavier** : ordre de tabulation = ordre visuel ; `Échap` ferme toute superposition (menu, drawer, modal, context menu) ; flèches ↑↓ parcourent les menus/listes ; `←/→` parcourent onglets et radiogroups ; activation au `Entrée`/`Espace`.
4. **Sǩmantique** : rôles ARIA sur les widgets composites (`menubar`, `menu`, `menuitem`, `tablist/tab`, `radiogroup/radio`, `switch`, `progressbar`, `log`, `dialog`, `complementary`, `region`, `status`) ; `aria-label` sur toute icône sans texte ; contenu dynamique annoncé via `aria-live="polite"` (chat, terminal, toasts).
5. **Cible tactile** : ≥ 28 px côté cluster (boutons), 40-48 px pour le dock en tablette.
6. **Mouvement** : `prefers-reduced-motion: reduce` → toutes les durées à 0.01 ms (média query dans `base.css`) + option utilisateur « Réduire les animations » dans Paramètres (équivalent).

---

## 2. Composants de base

### 2.1 Button — `.ds-btn`

Bouton d'action. Quatre variants, trois tailles.

| Props (TS) | Type | Défaut | Notes |
|---|---|---|---|
| `variant` | `'primary' \| 'secondary' \| 'ghost' \| 'danger'` | `'secondary'` | `--ds-btn--{variant}` |
| `size` | `'sm' \| 'md' \| 'lg'` | `'md'` | hauteurs 28/36/44 px |
| `disabled` | `boolean` | `false` | rendu `[disabled]` + `aria-disabled` |
| `icon` | `ReactNode` | — | svg avant le label |
| `aria-label` | `string` | requis si `iconOnly` | |
| `onClick` | `(e) => void` | — | |

**États** : repos / hover (variant plus clair ou surface+1) / focus (ring) / active (`scale(0.98)` + variant press) / disabled (`surface-2` + `text-tertiary`, `cursor: not-allowed`).
**A11y** : `<button>` natif ; danger destructive → confirmer via Modal si irréversible.
**Tokens** : `--color-accent(-hover/-press)`, `--color-on-accent`, `--color-surface-2/3`, `--color-danger-bg`, `--radius-sm`.

Variant icon-only : `.ds-btn--icon` (carré, `width` = hauteur).

### 2.2 Input — `.ds-input`

Champ texte mono-ligne. Props : `value`, `onChange`, `placeholder`, `type`, `invalid` (→ `.ds-input--invalid` + `aria-invalid`), `disabled`, `aria-label`.
**États** : repos (bordure `--color-border-strong`) / hover (bordure `text-tertiary`) / focus (bordure `accent` + `--shadow-focus`) / invalid (bordure `danger`) / disabled (`surface-1`, texte `tertiary`).
Hauteur 36 px (md), 32 px en variante dense (explorateur, settings).

### 2.3 Search — `.ds-search`

Input avec icône loupe + border-radius `full`. Props : `value`, `onChange`, `placeholder`, `shortcutHint` (affiché dans le placeholder, ex. « ⌘K »). Utilisé : menu démarrer, explorateur, settings, barre globale.

### 2.4 Select — `.ds-select`

`<select>` natif stylé (chevron inline SVG). Même système d'états qu'Input. Pour > 7 options ou recherche, préférer un menu-popover (`.ds-context-menu` recyclé).

### 2.5 Toggle (switch) — `.ds-toggle`

Interrupteur binaire. `<button role="switch" aria-checked>`. Props : `checked`, `onChange`, `disabled`, `aria-label`.
**Motion** : knob en `translateX(18px)` + `--ease-spring` 200 ms ; fond `surface-3 → accent`.
**États** : off / on / hover (bordure) / focus (ring) / disabled (opacité 0.4).

### 2.6 Slider — `.ds-slider`

Range natif stylé (webkit + firefox). Props : `value`, `min`, `max`, `onChange`, `aria-label`, `fill` (pourcentage via custom property `--fill` pour le remplissage gradient).
**États** : thumb hover `scale(1.15)`, focus ring offset 4 px. Utilisé : volume (quick settings), taille du texte (settings).

---

## 3. Chrome du shell

### 3.1 Window — `.ds-window`

Fenêtre du gestionnaire. **Le composant central du shell.**

| Props (TS) | Type | Notes |
|---|---|---|
| `id` | `string` | unique, cible du minimize/restore |
| `title` | `string` | centre de la titlebar |
| `icon` | `ReactNode` | 16 px avant le titre |
| `state` | `'normal' \| 'minimized' \| 'maximized' \| 'closed'` | pilote classes + animations |
| `focused` | `boolean` | `--ds-window--active/inactive`, z-index 500 vs ordre DOM |
| `bounds` | `{x, y, width, height}` | px shell ; `maximized` ignore bounds |
| `resizable` | `boolean` (défaut `true`) | poignée `.ds-window__resize` bas-droite |
| `onFocus/onClose/onMinimize/onMaximize/onRestore/onMove/onResize` | callbacks | |
| `children` | `ReactNode` | contenu de l'app |

**Classes d'état** : `ds-window--active`, `--inactive`, `--maximized`, `--closing`, `--minimized`.
**Animations** (tokens `motion.windowAnimation`) :
- open : 220 ms `ease-out`, `opacity 0→1`, `scale .92→1`, `translateY 8px→0` ;
- close : 150 ms `ease-in`, `opacity 1→0`, `scale 1→.95` ;
- minimize : 200 ms `ease-in-out` vers l'icône dock (scale .2 + translateY 120%) ; restore : 220 ms inverse ;
- maximize : 200 ms `ease-in-out` sur rect + `radius 14px→0`.
**Titlebar** : 40 px, `surface-2` (active) / transparente (inactive), 3 contrôles 28 px (réduire, maximiser/restaurer, fermer — hover `danger-bg`). Double-clic titlebar = maximize/restore (paramétre shell).
**A11y** : `<section role="dialog" aria-label={title}>` (ou `aria-modal` pour les Fenêtres forcées) ; focus piégé dans les modales ; `Alt+Tab` géré par le shell ; contrôles focusables avec `aria-label`.
**Tokens** : `--radius-lg`, `--shadow-2/3`, `--z-window-focused`.

### 3.2 MenuBar — `.ds-menubar`

Barre supérieure 36 px, translucide (`color-mix` + `backdrop-filter: blur(20px)`). Items : `[role=menuitem]` avec `aria-expanded` ; le menu déroulant réutilise `.ds-context-menu`. Côté droit : statut cluster (`button` avec `aria-label` : assistant, réseau, batterie, notifications avec badge compteur, horlogge `tabular-nums`).
**Responsive < 1100 px*** : padding des items réduit à 4/8 px, libelés secondaires remplacsés par icônes.

### 3.3 Dock — `.ds-dock` + `.ds-dock__item`

Dock flottant bas-centre, pillule `--radius-xl`, translucide `blur(24px)`.

| Props item | Type | Notes |
|---|---|---|
| `icon` | `ReactNode` | 22 px |
| `label` | `string` | tooltip + `aria-label` |
| `running` | `boolean` | point accent sous l'icône (`--ds-dock__item--running`) |
| `onClick` | callback | lance/focus l'app |

**Motion** : hover = `translateY(-6px) scale(1.08)` 200 ms `--ease-spring` (seul overshoot du système) ; tooltip 100 ms fade + lift. Séparateurs `.ds-dock__separator`.
**Responsive < 1100 px** : items 40 px, gap 6 px.
**A11y** : `<nav aria-label="Dock">`, chaque item `<button aria-label>` ; l'état « running » est aussi conveyé par le tooltip (« Terminal (ouvert) »).

### 3.4 StartMenu — `.ds-startmenu`

Overlay 560 px (centré, au-dessus du dock), `blur(28px)`, `--radius-xl`, z 1100. Sections : Search → « Épinglées » (grille 4 col de `.ds-app-tile`) → « Suggestions » (`.ds-list-row`) → footer (`.ds-user-chip` + bouton power).
**Motion** : open 200 ms `ease-out` (opacity + translateY 12px + scale .98) ; close 150 ms.
**A11y** : `role="dialog" aria-label="Menu démarrer"` ; focus trap ; `Échap` ferme et rend le focus à l'icône dock ; tuiles en `role=button` naviguables au Tab, flèches optionnelles.
**AppTile** : `.ds-app-tile` (icône 44 px `--radius-md` + label 12 px), hover `surface-2`, active `scale(.96)`.

### 3.5 NotificationCenter — `.ds-notification-center`

Panneau droit 380 px sous la menubar (top 48 px), z 1100, `blur(28px)`. Header : titre + badge compteur + « Tout effacer ». Liste de `.ds-notification` (scroll).
**Notification** : icône 32 px + titre 14 px + corps 12 px `text-secondary` + horodatage `xs` ; variant `--unread` (bordure gauche accent) ; hover `surface-3`. Click → action (focus fenêtre source / dismiss).
**Toast** : `.ds-toast` 340 px, coin haut-droit (ou bas), z 1100, open 200 ms `spring` translateX 24px→0, auto-dismiss 6 s (pause au hover), `role="status"`.
**QuickSettings** : grille 4 tuiles (Wi-Fi, Bluetooth, Nuisible, Avion — `aria-pressed`) + slider volume. Tuile active = fond accent.
**A11y** : `role="region" aria-label` ; nouvelles notifications via `aria-live="polite"` ; badge compteur dans le `aria-label` de la cloche.

### 3.6 AssistantDrawer — `.ds-drawer`

Drawer droit 400 px (plein écran < 820 px), z 800, `--radius` gauche 0, bordure + `shadow-3`. Open 300 ms `ease-out` translateX 100%→0.
**Header** : avatar gradient 36 px + nom + statut (`status-dot` vert + contexte), boutons épingler / nouvelle conversation / fermer (`Échap`).
**Body** : `role="log" aria-live="polite"`, bulles :
- `.ds-chat-bubble--user` : aligné droite, fond accent, coin bas-droit carré ;
- `.ds-chat-bubble--assistant` : aligné gauche, `surface-2` + bordure subtle ;
- `.ds-chat-bubble--tool` : pointillés `--color-border-strong`, mono 12 px (appels d'outils) ;
- `.ds-typing` : 3 points 1.2 s infinis (réservé « en cours d'écriture », annoncé par `.ds-sr-only`).
**Footer** : chips de suggestions (`.suggest-chip`, scroll horizontal) + textarea 2 lignes + bouton envoyer ; `⇧Entrée` = nouvelle ligne, `Entrée` = envoyer.
**Sécurité UI** : action destructive de l'agent → bouton + Modal de confirmation (jamais d'action irréversible sans confirm).

### 3.7 Settings — `.ds-settings`

App plein écran (fenêtre maximisée) : nav 240 px + contenu scrollable.
- **Nav** : `.ds-settings__nav-item` (`aria-current="page"` = actif : fond `surface-2` + barre accent 3 px) ; recherche en haut.
- **Groupe** : `.ds-settings-group` (carte `surface-2`, `--radius-md`) contenant des `.ds-settings-row` (label + description + contrôle à droite).
- Contrôles types : `theme-preview` (radiogroup Sombre/Clair/Auto), `accent-swatch` (radiogroup 5 couleurs), slider taille texte, toggles, `ds-segmented`.
**Responsive < 820 px*** : nav passe en barre horizontale scrollable (média query dans `base.css`).
**A11y** : `<nav aria-label>`, <main>`, radiogroups au clavier (flèches), chaque contrôle a un `aria-label`.

---

## 4. Composants utilitaires

### 4.1 Tabs — `.ds-tabs` / `.ds-tab`
`role="tablist"` + `role="tab" aria-selected` ; actif = texte primary + soulignement 2 px accent (`::after`) ; hover texte primary ; navigation `←/→` ; panels liés par `aria-controls`.

### 4.2 SegmentedControl — `.ds-segmented`
Pilule `surface-2` + items `radiogroup/radio` ; actif = `surface-3` + `shadow-1`. Pour ≤ 4 options mutuellement exclusives (vue explorateur, theme, comportement fenêtres).

### 4.3 Badge — `.ds-badge--{accent|success|warning|danger}`
Pill 11 px, fond `color-mix(sǩmantique 18-22%, transparent)`, texte sémantique (contrastes vérifiés). Compteur de la cloche : fond `danger-bg` + texte blanc (4.6:1).

### 4.4 ListRow — `.ds-list-row`
Ligne de liste 8/12 px ; hover `surface-2` ; `aria-selected="true"` = fond + barre accent gauche. Utilisée : suggestions du menu démarrer, arborescence explorateur, paramètres.

### 4.5 Tooltip — `.ds-tooltip`
`surface-3` + bordure + `shadow-2`, 12 px, z 1200, fade 100 ms. Déclenchement hover (delay 300 ms) ou focus (immédiat). Ne jamais contenir d'info critique seule (le `aria-label` porte l'info).

### 4.6 ContextMenu — `.ds-context-menu`
Menu popover 200 px min, `surface-3`, `--radius-md`, z 1100, open `ease-out` fast. Items `.ds-context-menu__item` (hover = fond accent + `on-accent`), variantes `--danger`, séparateurs, raccourcis à droite (`.ds-context-menu__shortcut`).
**A11y** : `role="menu"` + `menuitem`, focus trap, flèches ↑↓, `Échap` ferme, focus rendu à l'élément d'origine. Ouverture : clic droit ou `Menu`/`Shift+F10`.

### 4.7 Modal — `.ds-modal-backdrop` + `.ds-modal`
Backdrop `rgba(0,0,0,.5)` + `blur(4px)`, z 900, fade 150 ms ; boîte 440 px `surface-1` `--radius-lg` `shadow-3`, open 220 ms. Title 20 px + body + actions alignées droite.
**A11y** : `role="dialog" aria-modal="true" aria-labelledby` ; focus trap + restore au close ; `Échap` ferme (sauf confirmation bloquante) ; bouton destructif = `ds-btn--danger` + libellé explicite.

### 4.8 Scrollbar — `.ds-scroll`
10 px, thumb `border-strong` (hover `text-tertiary`), track transparent, `scrollbar-width: thin` Firefox.

### 4.9 Wallpaper
Fond d'écran : dégradé 160° `wall-gradient-start/mid/end` + 3 voiles radiaux aurora (`--wall-aurora-1/2/3`). Export vectoriel : `exports/wallpaper.svg`. Thème clair = voiles pastel (tokens `wall-*` du thème light).

---

## 5. Notes d'implémentation

### 5.1 Exemple de props React (fenêtre)

```tsx
interface WindowProps {
  id: string;
  title: string;
  icon?: ReactNode;
  state?: 'normal' | 'minimized' | 'maximized' | 'closed';
  focused?: boolean;
  bounds?: { x: number; y: number; width: number; height: number };
  resizable?: boolean;
  onFocus?: () => void;
  onClose?: () => void;
  onMinimize?: () => void;
  onMaximize?: () => void;
  onRestore?: () => void;
  onMove?: (b: Bounds) => void;
  onResize?: (b: Bounds) => void;
  children?: ReactNode;
}
```

Le DOM rendu suit `mockups/windows.html` : `section.ds-window[--active|--inactive|--maximized]` > `header.ds-window__titlebar` (icône, titre, 3 contrôles) > `div.ds-window__body` > `span.ds-window__resize`.

### 5.2 Stratégie de thème

`tokens.css` définit les deux palettes ; la bascule = `document.documentElement.dataset.theme`. Les composants ne lisent jamais de couleur littérale. Le « thème système » écoute `matchMedia('(prefers-color-scheme: light)')`.

### 5.3 Stack de focus shell

Ordre : menubar → fenêtre focalisée (contenu) → dock → overlays ouverts (drawer > notifications > menu démarrer, selon z). `Tab` cyclique dans les overlays (focus trap) ; `Alt+Tab` géré au niveau shell (pas CSS).

### 5.4 Raccourcis clavier globaux (spécifiés, à câbler)

| Raccourci | Action |
|---|---|
| `⌘K` / `Ctrl+K` | recherche globale (menu démarrer focusé) |
| `⌘Space` | menu démarrer |
| `⌘/` | drawer assistant IA |
| `Échap` | fermer la superposition au-dessus (context menu > notifications > menu démarrer > drawer) |
| `⌘W` / `Ctrl+W` | fermer la fenêtre focalisée |
| `⌘M` | réduire la fenêtre focalisée |
| `Alt+Tab` | faire défiler les fenêtres |
| `F2` | renommer la sélection (explorateur) |
| `Suppr` | corbeille (explorateur, avec confirmation si irréversible) |

---

## 6. Checklist d'acceptation (couverture)

- [x] Écrans point 2 maquettés : boot, lock, bureau, gestionnaire de fenêtres, dock/taskbar, menu démarrer, centre de notifications, drawer assistant, paramètres → `mockups/` (exports dans `exports/`).
- [x] Apps point 3 : terminal, éditeur, explorateur, calculatrice, panneau agent → `mockups/app-*.html`.
- [x] Tokens exportés en JSON (`tokens.json`, format W3C DTCG) + CSS (`tokens.css`).
- [x] Chaque composant a ses états (repos/hover/focus/active/disabled) — matrice visuelle dans `mockups/design-system.html`, hooks `[data-state]` dans `base.css`.
- [x] Accessibilité documentée : contrastes AA vérifiés par script (`a11y/contrast-report.md`), focus visible global, navigation clavier (§1, §5.4), reduced-motion.
- [x] Responsive desktop/tablette : breakpoints `<1100px` et `<820px` dans `base.css` + schémas dans `design-system.html`.
- [x] Animations de fenêtre avec durées : `tokens.json → motion.windowAnimation` + tableau dans `design-system.html`.