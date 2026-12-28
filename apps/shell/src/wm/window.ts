/**
 * Vue d'une fenêtre — DOM + gestes (drag, resize 8 bords, snap) (§3.1 SPEC-COMPONENTS).
 *
 * Contraintes CSP vérifiées (probe t_63780a2f) :
 *  - aucun attribut `style=""` en markup ni `setAttribute('style',…)` (bloqués) ;
 *    le positionnement passe par le CSSOM (`el.style.transform/…`), autorisé ;
 *  - aucun `<script>`/`<style>` inline.
 *
 * Perf : drag/resize coalescés en rAF, `transform: translate3d` pour le
 * déplacement (composité), width/height seulement au resize (layout local).
 */
import type { AppDefinition } from '../bridge/contract';
import { iconEl } from '../chrome/icons';
import {
  clampBounds, dragBounds, resizeBounds, snapBounds, snapZoneAt,
  type Bounds, type SnapZone,
} from './geometry';

export type WinState = 'normal' | 'minimized' | 'maximized';

export interface WindowCallbacks {
  onFocus(): void;
  onClose(): void;
  onMinimize(): void;
  onToggleMaximize(): void;
  onBoundsChanged(): void;
  onDragState?(dragging: boolean): void;
}

const EDGES = ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'] as const;

export class WindowView {
  readonly el: HTMLElement;
  readonly body: HTMLElement;
  private titlebar: HTMLElement;
  private titleEl: HTMLElement;
  private maxBtn: HTMLButtonElement;
  private state: WinState = 'normal';
  private bounds: Bounds;
  private min: { w: number; h: number };
  private cb: WindowCallbacks;
  private dragRaf = 0;
  private pendingDrag: { start: Bounds; dx: number; dy: number } | null = null;
  private resizeRaf = 0;
  private pendingResize: { start: Bounds; edge: string; dx: number; dy: number } | null = null;
  private snapZone: SnapZone = 'none';
  private preMaxBounds: Bounds | null = null;
  private workarea: () => Bounds;
  private viewport: () => { w: number; h: number };
  private snapPreview: HTMLElement | null;
  private destroyed = false;

  constructor(
    def: AppDefinition,
    windowId: string,
    initial: Bounds,
    workarea: () => Bounds,
    viewport: () => { w: number; h: number },
    snapPreview: HTMLElement | null,
    cb: WindowCallbacks,
  ) {
    this.cb = cb;
    this.workarea = workarea;
    this.viewport = viewport;
    this.snapPreview = snapPreview;
    this.min = def.minSize;
    this.bounds = clampBounds(initial, this.min, workarea());

    // -- Structure (§3.1) : section.ds-window[role=dialog] > titlebar + body --
    this.el = document.createElement('section');
    this.el.className = 'ds-window ds-window--inactive';
    this.el.setAttribute('role', 'dialog');
    this.el.setAttribute('aria-label', def.title);
    this.el.dataset.windowId = windowId;
    this.el.dataset.appId = def.id;

    this.titlebar = document.createElement('header');
    this.titlebar.className = 'ds-window__titlebar';

    const iconWrap = document.createElement('span');
    iconWrap.className = 'ds-window__icon';
    iconWrap.appendChild(iconEl(def.icon, 16));
    this.titlebar.appendChild(iconWrap);

    this.titleEl = document.createElement('span');
    this.titleEl.className = 'ds-window__title';
    this.titleEl.textContent = def.title;
    this.titlebar.appendChild(this.titleEl);

    const controls = document.createElement('div');
    controls.className = 'ds-window__controls';
    const minBtn = this.controlBtn('minimize', 'Réduire', () => this.cb.onMinimize());
    this.maxBtn = this.controlBtn('maximize', 'Maximiser', () => this.cb.onToggleMaximize());
    const closeBtn = this.controlBtn('close', 'Fermer', () => this.cb.onClose(), true);
    controls.append(minBtn, this.maxBtn, closeBtn);
    this.titlebar.appendChild(controls);
    this.el.appendChild(this.titlebar);

    this.body = document.createElement('div');
    this.body.className = 'ds-window__body';
    this.el.appendChild(this.body);

    // Poignées de resize (8 bords/corners) — classes shell.css (curseurs).
    for (const edge of EDGES) {
      const h = document.createElement('div');
      h.className = `ds-window__handle ds-window__handle--${edge}`;
      h.dataset.edge = edge;
      h.setAttribute('aria-hidden', 'true');
      this.el.appendChild(h);
    }

    this.applyBounds();
    this.bindGestures();
  }

  private controlBtn(iconName: string, label: string, onClick: () => void, danger = false): HTMLButtonElement {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'ds-window__control' + (danger ? ' ds-window__control--close' : '');
    b.setAttribute('aria-label', label);
    b.title = label;
    b.appendChild(iconEl(iconName, 14));
    b.addEventListener('click', (e) => { e.stopPropagation(); onClick(); });
    return b;
  }

  // -------------------------------------------------------------------------
  // Gestes
  // -------------------------------------------------------------------------

  private bindGestures(): void {
    // Focus au premier contact (capture : avant les apps).
    this.el.addEventListener('pointerdown', () => this.cb.onFocus(), { capture: true });

    // Drag par la titlebar (sauf contrôles).
    this.titlebar.addEventListener('pointerdown', (e) => {
      if ((e.target as HTMLElement).closest('.ds-window__control')) return;
      if (e.button !== 0) return;
      if (this.state === 'maximized') return; // pas de drag depuis maximisé (restore d'abord)
      e.preventDefault();
      this.cb.onFocus();
      const startX = e.clientX;
      const startY = e.clientY;
      const start = { ...this.bounds };
      this.el.classList.add('ds-window--dragging');
      this.cb.onDragState?.(true);
      this.titlebar.setPointerCapture(e.pointerId);

      const move = (ev: PointerEvent): void => {
        this.pendingDrag = { start, dx: ev.clientX - startX, dy: ev.clientY - startY };
        if (!this.dragRaf) {
          this.dragRaf = requestAnimationFrame(() => {
            this.dragRaf = 0;
            if (!this.pendingDrag || this.destroyed) return;
            const b = dragBounds(this.pendingDrag.start, { x: this.pendingDrag.dx, y: this.pendingDrag.dy });
            this.bounds = b;
            this.applyPosition();
            this.updateSnap(ev.clientX, ev.clientY);
          });
        }
      };
      const up = (ev: PointerEvent): void => {
        this.titlebar.removeEventListener('pointermove', move);
        this.titlebar.removeEventListener('pointerup', up);
        this.titlebar.removeEventListener('pointercancel', up);
        if (this.dragRaf) { cancelAnimationFrame(this.dragRaf); this.dragRaf = 0; }
        this.el.classList.remove('ds-window--dragging');
        this.cb.onDragState?.(false);
        this.hideSnap();
        const zone = this.snapZone;
        this.pendingDrag = null;
        this.snapZone = 'none';
        if (zone !== 'none') {
          this.applySnap(zone);
        } else {
          this.bounds = clampBounds(this.bounds, this.min, this.workarea());
          this.applyBounds();
          this.cb.onBoundsChanged();
        }
        void ev;
      };
      this.titlebar.addEventListener('pointermove', move);
      this.titlebar.addEventListener('pointerup', up);
      this.titlebar.addEventListener('pointercancel', up);
    });

    // Double-clic titlebar : maximize/restore.
    this.titlebar.addEventListener('dblclick', (e) => {
      if ((e.target as HTMLElement).closest('.ds-window__control')) return;
      this.cb.onToggleMaximize();
    });

    // Resize par les poignées.
    for (const handle of this.el.querySelectorAll<HTMLElement>('.ds-window__handle')) {
      handle.addEventListener('pointerdown', (e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        e.stopPropagation();
        this.cb.onFocus();
        if (this.state === 'maximized') return;
        const edge = handle.dataset.edge ?? 'se';
        const startX = e.clientX;
        const startY = e.clientY;
        const start = { ...this.bounds };
        this.el.classList.add('ds-window--resizing');
        handle.setPointerCapture(e.pointerId);

        const move = (ev: PointerEvent): void => {
          this.pendingResize = { start, edge, dx: ev.clientX - startX, dy: ev.clientY - startY };
          if (!this.resizeRaf) {
            this.resizeRaf = requestAnimationFrame(() => {
              this.resizeRaf = 0;
              if (!this.pendingResize || this.destroyed) return;
              this.bounds = resizeBounds(
                this.pendingResize.start, this.pendingResize.edge,
                { x: this.pendingResize.dx, y: this.pendingResize.dy },
                this.min, this.workarea(),
              );
              this.applyBounds();
            });
          }
        };
        const up = (): void => {
          handle.removeEventListener('pointermove', move);
          handle.removeEventListener('pointerup', up);
          handle.removeEventListener('pointercancel', up);
          if (this.resizeRaf) { cancelAnimationFrame(this.resizeRaf); this.resizeRaf = 0; }
          this.el.classList.remove('ds-window--resizing');
          this.pendingResize = null;
          this.cb.onBoundsChanged();
        };
        handle.addEventListener('pointermove', move);
        handle.addEventListener('pointerup', up);
        handle.addEventListener('pointercancel', up);
      });
    }
  }

  private updateSnap(clientX: number, clientY: number): void {
    const vp = this.viewport();
    const zone = snapZoneAt({ x: clientX, y: clientY }, vp);
    if (zone !== this.snapZone) {
      this.snapZone = zone;
      this.showSnap(zone);
    }
  }

  private showSnap(zone: SnapZone): void {
    if (!this.snapPreview) return;
    const b = snapBounds(zone, this.workarea());
    if (!b) { this.snapPreview.hidden = true; return; }
    this.snapPreview.hidden = false;
    this.snapPreview.dataset.zone = zone;
    // Positionnement CSSOM (CSP : pas d'attribut style en markup).
    this.snapPreview.style.translate = `${b.x}px ${b.y}px`;
    this.snapPreview.style.width = `${b.w}px`;
    this.snapPreview.style.height = `${b.h}px`;
  }

  private hideSnap(): void {
    if (this.snapPreview) this.snapPreview.hidden = true;
  }

  private applySnap(zone: SnapZone): void {
    const b = snapBounds(zone, this.workarea());
    if (!b) return;
    if (zone === 'maximize') {
      this.preMaxBounds = { ...this.bounds };
      this.state = 'maximized';
      this.el.classList.add('ds-window--maximized');
      this.bounds = { x: b.x, y: b.y, w: b.w, h: b.h };
      this.refreshMaxBtn();
    } else {
      this.state = 'normal';
      this.bounds = b;
    }
    this.applyBounds();
    this.cb.onBoundsChanged();
  }

  /** Remplace le bouton maximize/restore ET sa référence (replaceWith détache l'ancien). */
  private refreshMaxBtn(): void {
    const iconName = this.state === 'maximized' ? 'restore' : 'maximize';
    const label = this.state === 'maximized' ? 'Restaurer' : 'Maximiser';
    const btn = this.controlBtn(iconName, label, () => this.cb.onToggleMaximize());
    this.maxBtn.replaceWith(btn);
    this.maxBtn = btn;
  }

  // -------------------------------------------------------------------------
  // État / rendu
  // -------------------------------------------------------------------------

  /** Applique bounds + position (CSSOM). */
  applyBounds(): void {
    this.applyPosition();
    this.el.style.width = `${this.bounds.w}px`;
    this.el.style.height = `${this.bounds.h}px`;
  }

  private applyPosition(): void {
    // Propriété CSS `translate` (indépendante de `transform`) : les
    // animations d'ouverture/fermeture/réduction de base.css Animent `transform`
    // sans écraser le positionnement. CSSOM uniquement (CSP).
    this.el.style.translate = `${Math.round(this.bounds.x)}px ${Math.round(this.bounds.y)}px`;
  }

  setZ(z: number): void {
    this.el.style.zIndex = String(z);
  }

  setActive(active: boolean): void {
    this.el.classList.toggle('ds-window--active', active);
    this.el.classList.toggle('ds-window--inactive', !active);
    if (active) this.el.removeAttribute('aria-hidden');
  }

  setTitle(title: string): void {
    this.titleEl.textContent = title;
    this.el.setAttribute('aria-label', title);
  }

  getState(): WinState { return this.state; }
  getBounds(): Bounds { return { ...this.bounds }; }

  getMinimized(): boolean { return this.state === 'minimized'; }

  /** Minimise (animation vers le dock) puis masque. */
  minimize(): void {
    if (this.state === 'minimized') return;
    this.state = 'minimized';
    this.el.classList.add('ds-window--minimizing');
    const done = (): void => {
      if (this.destroyed) return;
      this.el.classList.remove('ds-window--minimizing');
      this.el.classList.add('ds-window--minimized');
      this.el.setAttribute('aria-hidden', 'true');
    };
    // Fallback si prefers-reduced-motion coupe la transition.
    const t = window.setTimeout(done, 220);
    this.el.addEventListener('transitionend', done, { once: true });
    void t;
  }

  /** Restaure depuis minimized (ou dé-maximise). */
  restore(fromMinimized = true): void {
    if (fromMinimized && this.state === 'minimized') {
      this.state = 'normal';
      this.el.classList.remove('ds-window--minimized');
      this.el.removeAttribute('aria-hidden');
      // Force un reflow pour rejouer l'animation d'entrée.
      void this.el.offsetWidth;
      this.el.classList.add('ds-window--restoring');
      window.setTimeout(() => this.el.classList.remove('ds-window--restoring'), 240);
    }
    if (this.state === 'maximized') this.toggleMaximizeInternal();
  }

  /** Bascule maximisé/normal (conserve les bounds précédentes). */
  toggleMaximize(): void {
    if (this.state === 'minimized') this.restore();
    this.toggleMaximizeInternal();
  }

  private toggleMaximizeInternal(): void {
    const work = this.workarea();
    if (this.state === 'maximized') {
      this.state = 'normal';
      this.el.classList.remove('ds-window--maximized');
      if (this.preMaxBounds) this.bounds = clampBounds(this.preMaxBounds, this.min, work);
      this.preMaxBounds = null;
    } else {
      this.preMaxBounds = { ...this.bounds };
      this.state = 'maximized';
      this.el.classList.add('ds-window--maximized');
      this.bounds = { x: work.x, y: work.y, w: work.w, h: work.h };
    }
    // Icône du bouton max à jour.
    this.refreshMaxBtn();
    this.applyBounds();
    this.cb.onBoundsChanged();
  }

  /** Reclamp après changement de viewport (resize onglet). */
  reclamp(): void {
    const work = this.workarea();
    this.bounds = clampBounds(this.bounds, this.min, work);
    this.applyBounds();
    this.cb.onBoundsChanged();
  }

  /** Animation d'ouverture (classée au montage). */
  playOpen(): void {
    this.el.classList.add('ds-window--opening');
    window.setTimeout(() => this.el.classList.remove('ds-window--opening'), 240);
  }

  /** Animation de fermeture ; retire l'élément du DOM à la fin. */
  playClose(onDone: () => void): void {
    this.el.classList.add('ds-window--closing');
    let fired = false;
    const done = (): void => {
      if (fired) return;
      fired = true;
      onDone();
    };
    this.el.addEventListener('transitionend', done, { once: true });
    window.setTimeout(done, 180); // fallback reduced-motion
  }

  destroy(): void {
    this.destroyed = true;
    this.el.remove();
  }
}