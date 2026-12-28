/**
 * Menu démarrer (§3.4 SPEC-COMPONENTS) : grille `.ds-startmenu__grid` de
 * `.ds-app-tile` (base.css), recherche, fermeture Échap/clic extérieur,
 * piège de focus (a11y), ouverture par Ctrl/⌘+Space.
 */
import type { AppDefinition, AppId } from '../bridge/contract';
import { iconEl } from './icons';

export interface StartMenuOptions {
  registry: AppDefinition[];
  onLaunch(appId: AppId): void;
}

export class StartMenu {
  readonly el: HTMLElement;
  private opts: StartMenuOptions;
  private open = false;
  private searchInput: HTMLInputElement;
  private gridEl: HTMLElement;
  private previouslyFocused: HTMLElement | null = null;
  private keyHandler: ((e: KeyboardEvent) => void) | null = null;
  private outsideHandler: ((e: MouseEvent) => void) | null = null;

  constructor(opts: StartMenuOptions) {
    this.opts = opts;
    this.el = document.createElement('div');
    this.el.className = 'ds-startmenu';
    this.el.hidden = true;
    this.el.setAttribute('role', 'dialog');
    this.el.setAttribute('aria-label', 'Menu démarrer');

    this.searchInput = document.createElement('input');
    this.searchInput.type = 'search';
    this.searchInput.className = 'ds-input ds-startmenu__search';
    this.searchInput.placeholder = 'Rechercher une application…';
    this.searchInput.setAttribute('aria-label', 'Rechercher une application');
    this.searchInput.addEventListener('input', () => this.filter(this.searchInput.value));

    this.gridEl = document.createElement('div');
    this.gridEl.className = 'ds-startmenu__grid';
    this.gridEl.setAttribute('role', 'list');

    for (const def of this.opts.registry) {
      const tile = document.createElement('button');
      tile.type = 'button';
      tile.className = 'ds-app-tile';
      tile.setAttribute('role', 'listitem');
      tile.dataset.appId = def.id;
      tile.dataset.label = def.title.toLowerCase();

      const iconBox = document.createElement('span');
      iconBox.className = 'ds-app-tile__icon';
      iconBox.appendChild(iconEl(def.icon, 22));

      const label = document.createElement('span');
      label.className = 'ds-app-tile__label';
      label.textContent = def.title;

      tile.append(iconBox, label);
      tile.addEventListener('click', () => {
        this.hide();
        this.opts.onLaunch(def.id);
      });
      this.gridEl.appendChild(tile);
    }

    this.el.append(this.searchInput, this.gridEl);
  }

  show(): void {
    if (this.open) return;
    this.open = true;
    this.previouslyFocused = document.activeElement as HTMLElement | null;
    this.el.hidden = false;
    this.searchInput.value = '';
    this.filter('');
    // Piège de focus + Échap.
    this.keyHandler = (e: KeyboardEvent) => {
      if (e.key === 'Escape') { e.preventDefault(); this.hide(); }
      if (e.key === 'Tab') this.trapFocus(e);
    };
    document.addEventListener('keydown', this.keyHandler, true);
    this.outsideHandler = (e: MouseEvent) => {
      if (!this.el.contains(e.target as Node)) this.hide();
    };
    const handler = this.outsideHandler;
    window.setTimeout(() => { if (this.open) document.addEventListener('mousedown', handler); }, 0);
    this.searchInput.focus();
  }

  hide(): void {
    if (!this.open) return;
    this.open = false;
    this.el.hidden = true;
    if (this.keyHandler) { document.removeEventListener('keydown', this.keyHandler, true); this.keyHandler = null; }
    if (this.outsideHandler) { document.removeEventListener('mousedown', this.outsideHandler); this.outsideHandler = null; }
    this.previouslyFocused?.focus?.();
    this.previouslyFocused = null;
  }

  toggle(): void {
    if (this.open) this.hide();
    else this.show();
  }

  get isOpen(): boolean { return this.open; }

  private filter(query: string): void {
    const q = query.trim().toLowerCase();
    let first: HTMLElement | undefined;
    for (const item of this.gridEl.children) {
      const el = item as HTMLElement;
      const match = !q || (el.dataset.label ?? '').includes(q);
      el.hidden = !match;
      if (match && !first) first = el;
    }
    if (first && q) first.focus();
  }

  private trapFocus(e: KeyboardEvent): void {
    const focusables = [...this.el.querySelectorAll<HTMLElement>('button, input')]
      .filter((el) => !el.hidden && el.offsetParent !== null);
    if (focusables.length === 0) return;
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  }
}