/**
 * WindowManager — état + DOM des fenêtres (§5.10, carte périmètre 1).
 *
 * - création/destruction, drag/resize/snap (délégués à WindowView), z-order,
 *   minimize/maximize/close, focus clavier (Alt+Tab MRU, Ctrl+W, Ctrl+M) ;
 *   singletons (reclic = focaliser) ;
 * - sérialisation `session.json` (§5.10.3) + restauration validée/clampée ;
 * - notification `onChange` (persist débounce 300 ms côté state/session.ts).
 */
import type { AppContext, AppDefinition, AppId } from '../bridge/contract';
import {
  cascadeOrigin, clampBounds, validateRestoreBounds,
  DOCK_RESERVE, MENUBAR_H, type Bounds,
} from './geometry';
import { WindowView, type WinState } from './window';

/** Une fenêtre gérée. */
export interface ManagedWindow {
  id: string;
  appId: AppId;
  def: AppDefinition;
  args: Record<string, unknown>;
  view: WindowView;
  ctx: AppContext;
  unmount: (() => void) | null;
  z: number;
  state: WinState;
  /** Ordre MRU (0 = plus récent). */
  mru: number;
}

/** Fenêtre restaurée depuis session.json (§5.10.3). */
export interface RestoreWindow {
  id: string;
  app: AppId;
  title?: string;
  x: number; y: number; w: number; h: number;
  state?: 'normal' | 'minimized' | 'maximized';
  z?: number;
  args?: Record<string, unknown>;
}

export interface WindowManagerOptions {
  layer: HTMLElement;
  snapPreview: HTMLElement | null;
  registry: Map<AppId, AppDefinition>;
  createContext(appId: AppId, windowId: string, args: Record<string, unknown>): AppContext;
  onChange(): void;
  /** Ouvrir le menu démarrer (Ctrl+Space) — câblé par main.ts. */
  onToggleStartMenu?(): void;
}

export class WindowManager {
  private windows = new Map<string, ManagedWindow>();
  private zCounter = 100;
  private idCounter = 0;
  private mruCounter = 0;
  private focusedId: string | null = null;
  private opts: WindowManagerOptions;
  private disposed = false;

  constructor(opts: WindowManagerOptions) {
    this.opts = opts;
    window.addEventListener('resize', () => this.reclampAll());
    window.addEventListener('keydown', (e) => this.onKeydown(e));
  }

  // -------------------------------------------------------------------------
  // Workarea
  // -------------------------------------------------------------------------

  workarea(): Bounds {
    const w = window.innerWidth;
    const h = window.innerHeight;
    return { x: 0, y: MENUBAR_H, w, h: Math.max(200, h - MENUBAR_H - DOCK_RESERVE) };
  }

  viewport(): { w: number; h: number } {
    return { w: window.innerWidth, h: window.innerHeight };
  }

  // -------------------------------------------------------------------------
  // Cycle de vie
  // -------------------------------------------------------------------------

  /** Ouvre (ou focalise si singleton existant). Retourne l'id ou null. */
  open(appId: AppId, args: Record<string, unknown> = {}, restore?: RestoreWindow | null): string | null {
    const def = this.opts.registry.get(appId);
    if (!def) {
      console.error('[wm] app inconnue au registre :', appId);
      return null;
    }
    if (def.singleton) {
      for (const w of this.windows.values()) {
        if (w.appId === appId && w.state !== 'minimized') { this.focus(w.id); return w.id; }
      }
      // Singleton minimisé : on le restaure plutôt que d'en créer un autre.
      for (const w of this.windows.values()) {
        if (w.appId === appId) { this.restoreWindow(w.id); return w.id; }
      }
    }

    const id = restore?.id ?? `w_${++this.idCounter}`;
    // Si l'id restauré entre en collision (compteur local), on incrémente.
    let finalId = id;
    while (this.windows.has(finalId)) finalId = `w_${++this.idCounter}`;

    const work = this.workarea();
    const initial: Bounds = restore
      ? (validateRestoreBounds(restore, def.minSize, work) ?? this.cascade(def))
      : this.cascade(def);

    const ctx = this.opts.createContext(appId, finalId, restore?.args ?? args);
    const view = new WindowView(
      def, finalId, initial,
      () => this.workarea(), () => this.viewport(),
      this.opts.snapPreview,
      {
        onFocus: () => this.focus(finalId),
        onClose: () => this.close(finalId),
        onMinimize: () => this.minimize(finalId),
        onToggleMaximize: () => this.toggleMaximize(finalId),
        onBoundsChanged: () => { this.touch(finalId); this.opts.onChange(); },
      },
    );
    this.opts.layer.appendChild(view.el);

    const managed: ManagedWindow = {
      id: finalId, appId, def, args: restore?.args ?? args,
      view, ctx, unmount: null,
      z: ++this.zCounter, state: 'normal', mru: ++this.mruCounter,
    };
    this.windows.set(finalId, managed);
    view.setZ(managed.z);
    view.playOpen();

    // Montage de l'app (unmount idempotent exigé §5.10.1).
    try {
      managed.unmount = def.mount(view.body, ctx);
    } catch (e) {
      console.error('[wm] mount échoué', appId, e);
      managed.unmount = null;
    }

    // État restauré (minimized/maximized) après montage.
    if (restore?.state === 'minimized') {
      managed.state = 'minimized';
      view.minimize();
    } else if (restore?.state === 'maximized') {
      managed.state = 'maximized';
      view.toggleMaximize();
    }

    this.focus(finalId);
    this.opts.onChange();
    return finalId;
  }

  private cascade(def: AppDefinition): Bounds {
    const work = this.workarea();
    const size = def.defaultSize;
    const origin = cascadeOrigin(this.windows.size, work, size);
    return clampBounds(
      { x: origin.x, y: origin.y, w: Math.min(size.w, work.w), h: Math.min(size.h, work.h) },
      def.minSize, work,
    );
  }

  close(id: string): void {
    const w = this.windows.get(id);
    if (!w) return;
    this.windows.delete(id);
    if (this.focusedId === id) this.focusedId = null;
    // Fermeture animée puis nettoyage.
    w.view.playClose(() => {
      try { w.unmount?.(); } catch (e) { console.error('[wm] unmount', e); }
      w.view.destroy();
    });
    this.reindexZ();
    this.opts.onChange();
  }

  minimize(id: string): void {
    const w = this.windows.get(id);
    if (!w || w.state === 'minimized') return;
    w.state = 'minimized';
    w.view.minimize();
    if (this.focusedId === id) {
      this.focusedId = null;
      const next = this.topNonMinimized();
      if (next) this.focus(next);
    }
    this.opts.onChange();
  }

  restoreWindow(id: string): void {
    const w = this.windows.get(id);
    if (!w || w.state !== 'minimized') return;
    w.state = 'normal';
    w.view.restore(true);
    this.focus(id);
    this.opts.onChange();
  }

  toggleMaximize(id: string): void {
    const w = this.windows.get(id);
    if (!w) return;
    w.view.toggleMaximize();
    w.state = w.view.getState();
    this.opts.onChange();
  }

  focus(id: string): void {
    const w = this.windows.get(id);
    if (!w) return;
    if (w.state === 'minimized') { this.restoreWindow(id); return; }
    this.focusedId = id;
    w.mru = ++this.mruCounter;
    w.z = ++this.zCounter;
    w.view.setZ(w.z);
    w.view.setActive(true);
    for (const [oid, ow] of this.windows) {
      if (oid !== id) ow.view.setActive(false);
    }
    // Réindexe si le compteur z approche du palier drawer (800) : les
    // fenêtres restent dans [100, 480], sous drawer/modal/dock (SPEC §1).
    if (this.zCounter > 480) this.reindexZ();
  }

  /** Alt+Tab : bascule vers la fenêtre suivante du MRU. */
  cycleFocus(reverse = false): void {
    const visible = [...this.windows.values()]
      .filter((w) => w.state !== 'minimized')
      .sort((a, b) => (reverse ? a.mru - b.mru : b.mru - a.mru));
    if (visible.length < 2) return;
    const idx = visible.findIndex((w) => w.id === this.focusedId);
    const next = visible[(idx + 1) % visible.length];
    if (next) this.focus(next.id);
  }

  private topNonMinimized(): string | null {
    const visible = [...this.windows.values()]
      .filter((w) => w.state !== 'minimized')
      .sort((a, b) => b.mru - a.mru);
    return visible[0]?.id ?? null;
  }

  private reindexZ(): void {
    const sorted = [...this.windows.values()].sort((a, b) => a.z - b.z);
    let z = 100;
    for (const w of sorted) {
      w.z = ++z;
      w.view.setZ(w.z);
    }
    this.zCounter = z;
  }

  private touch(id: string): void {
    const w = this.windows.get(id);
    if (w) w.mru = ++this.mruCounter;
  }

  private reclampAll(): void {
    for (const w of this.windows.values()) {
      if (w.state !== 'minimized') w.view.reclamp();
    }
    this.opts.onChange();
  }

  // -------------------------------------------------------------------------
  // Clavier global (§5 SPEC-COMPONENTS)
  // -------------------------------------------------------------------------

  private onKeydown(e: KeyboardEvent): void {
    const mod = e.metaKey || e.ctrlKey;
    // Alt+Tab : défiler les fenêtres.
    if (e.altKey && e.key === 'Tab') {
      e.preventDefault();
      this.cycleFocus(e.shiftKey);
      return;
    }
    if (!mod) return;
    const key = e.key.toLowerCase();
    if (key === 'w' && this.focusedId) {
      e.preventDefault();
      this.close(this.focusedId);
    } else if (key === 'm' && this.focusedId) {
      e.preventDefault();
      this.minimize(this.focusedId);
    } else if (e.code === 'Space') {
      e.preventDefault();
      this.opts.onToggleStartMenu?.();
    }
  }

  // -------------------------------------------------------------------------
  // Sérialisation / restauration (session.json §5.10.3)
  // -------------------------------------------------------------------------

  /** État sérialisable (fenêtres + focus + drawer hint). */
  serialize(): RestoreWindow[] {
    const out: RestoreWindow[] = [];
    for (const w of this.windows.values()) {
      const b = w.view.getBounds();
      out.push({
        id: w.id,
        app: w.appId,
        title: w.def.title,
        x: Math.round(b.x), y: Math.round(b.y),
        w: Math.round(b.w), h: Math.round(b.h),
        state: w.state,
        z: w.z,
        args: w.args,
      });
    }
    // Tri par z pour restaurer l'ordre d'empilement.
    return out.sort((a, b) => (a.z ?? 0) - (b.z ?? 0));
  }

  focused(): string | null { return this.focusedId; }

  /** Fenêtres par app (pour l'indicateur dock + focusIfMatching editor). */
  byApp(appId: AppId): ManagedWindow[] {
    return [...this.windows.values()].filter((w) => w.appId === appId);
  }

  get(id: string): ManagedWindow | undefined { return this.windows.get(id); }

  count(): number { return this.windows.size; }

  /** Fenêtre de l'app la plus récente (pour setTitle/close du contexte). */
  latestOf(appId: AppId): ManagedWindow | undefined {
    const list = this.byApp(appId).sort((a, b) => b.mru - a.mru);
    return list[0];
  }

  /** Ferme toutes les fenêtres (cleanup test / redémarrage). */
  closeAll(): void {
    for (const id of [...this.windows.keys()]) this.close(id);
  }

  dispose(): void {
    this.disposed = true;
    this.closeAll();
  }

  get isDisposed(): boolean { return this.disposed; }
}