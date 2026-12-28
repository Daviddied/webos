/**
 * Dock / barre de tâches (§3.3 SPEC-COMPONENTS) : icônes des apps du registre,
 * indicateur « en cours d'exécution » (`ds-dock__item--running`, base.css),
 * tooltip au survol, clic = ouvrir/focaliser/restaurer, clic droit = menu
 * contextuel minimal (`ds-context-menu`, base.css).
 */
import type { AppDefinition, AppId } from '../bridge/contract';
import { iconEl } from './icons';

export interface DockOptions {
  registry: AppDefinition[];
  onLaunch(appId: AppId): void;
  /** Nombre de fenêtres ouvertes par app (indicateur). */
  counts(): Map<AppId, number>;
}

export class Dock {
  readonly el: HTMLElement;
  private opts: DockOptions;
  private items = new Map<AppId, HTMLButtonElement>();

  constructor(opts: DockOptions) {
    this.opts = opts;
    this.el = document.createElement('nav');
    this.el.className = 'ds-dock';
    this.el.setAttribute('aria-label', 'Barre des applications');

    for (const def of this.opts.registry) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'ds-dock__item';
      btn.dataset.appId = def.id;
      btn.setAttribute('aria-label', def.title);

      // Icône (22 px, conventions SPEC §1).
      const ic = document.createElement('span');
      ic.className = 'ds-dock__icon';
      ic.appendChild(iconEl(def.icon, 22));
      btn.appendChild(ic);

      // Tooltip (base.css : .ds-dock__tooltip, visible au survol).
      const tip = document.createElement('span');
      tip.className = 'ds-dock__tooltip';
      tip.textContent = def.title;
      btn.appendChild(tip);

      btn.addEventListener('click', () => this.opts.onLaunch(def.id));
      btn.addEventListener('contextmenu', (e) => {
        e.preventDefault();
        this.contextMenu(e.clientX, e.clientY, def);
      });
      this.el.appendChild(btn);
      this.items.set(def.id, btn);
    }
  }

  /** Met à jour les indicateurs d'exécution (classe --running, base.css). */
  refresh(): void {
    const counts = this.opts.counts();
    for (const [appId, btn] of this.items) {
      const n = counts.get(appId) ?? 0;
      btn.classList.toggle('ds-dock__item--running', n > 0);
      const def = this.opts.registry.find((d) => d.id === appId);
      const label = def?.title ?? appId;
      btn.setAttribute('aria-label', n === 0 ? `${label} — lancer` : `${label} — ${n} fenêtre(s)`);
    }
  }

  private contextMenu(x: number, y: number, def: AppDefinition): void {
    // Menu contextuel minimal (classes base.css .ds-context-menu*).
    const menu = document.createElement('div');
    menu.className = 'ds-context-menu';
    menu.setAttribute('role', 'menu');
    menu.tabIndex = -1;

    const openItem = document.createElement('button');
    openItem.type = 'button';
    openItem.className = 'ds-context-menu__item';
    openItem.setAttribute('role', 'menuitem');
    openItem.textContent = `Ouvrir ${def.title}`;
    openItem.addEventListener('click', () => { this.opts.onLaunch(def.id); menu.remove(); });

    menu.appendChild(openItem);
    document.body.appendChild(menu);
    // Positionnement CSSOM (CSP : pas d'attribut style en markup).
    menu.style.transform = `translate3d(${Math.min(x, window.innerWidth - 220)}px, ${Math.min(y, window.innerHeight - 90)}px, 0)`;

    const close = (e: MouseEvent): void => {
      if (!menu.contains(e.target as Node)) { menu.remove(); document.removeEventListener('mousedown', close); }
    };
    window.setTimeout(() => document.addEventListener('mousedown', close), 0);
    openItem.focus();
  }
}