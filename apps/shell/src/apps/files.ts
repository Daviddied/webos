/**
 * App Explorateur de fichiers — arborescence VFS via `ctx.fs.list`,
 * rafraîchie par les événements `fs.changed` (filtre préfixe client-side,
 * voir kernel-host.ts). Double-clic/Enter sur un fichier → `ctx.ui.open('editor', {path})`.
 *
 * Sécurité UI (§5.10.1) : noms de fichiers rendus via `textContent` uniquement.
 */
import type { AppContext, AppDefinition } from '../bridge/contract';
import type { DirEntry } from '../bridge/abi';
import { iconEl } from '../chrome/icons';

export const filesApp: AppDefinition = {
  id: 'files',
  title: 'Fichiers',
  icon: 'files',
  singleton: false,
  presentation: 'window',
  defaultSize: { w: 720, h: 480 },
  minSize: { w: 420, h: 280 },
  mount(root: HTMLElement, ctx: AppContext): () => void {
    root.classList.add('app', 'app--files');

    let current = typeof ctx.args.path === 'string' ? ctx.args.path : '/home/user';
    let entries: DirEntry[] = [];
    let destroyed = false;
    let refreshTimer = 0;
    let unwatch: (() => void) | null = null;

    /** (Ré)abonne le watch au dossier courant (préfixe = current). */
    const watchCurrent = (): void => {
      unwatch?.();
      unwatch = ctx.fs.watch(current, () => {
        if (refreshTimer) clearTimeout(refreshTimer);
        refreshTimer = window.setTimeout(() => void refresh(), 250);
      });
    };

    // -- Barre d'outils --
    const toolbar = document.createElement('div');
    toolbar.className = 'files__toolbar';

    const upBtn = document.createElement('button');
    upBtn.type = 'button';
    upBtn.className = 'ds-btn ds-btn--ghost ds-btn--sm';
    upBtn.setAttribute('aria-label', 'Dossier parent');
    upBtn.appendChild(iconEl('chevron', 16));
    upBtn.style.transform = 'rotate(90deg)'; // CSSOM (CSP) : chevron vers le haut

    const pathEl = document.createElement('div');
    pathEl.className = 'files__path';
    pathEl.setAttribute('role', 'toolbar');

    const refreshBtn = document.createElement('button');
    refreshBtn.type = 'button';
    refreshBtn.className = 'ds-btn ds-btn--ghost ds-btn--sm';
    refreshBtn.setAttribute('aria-label', 'Rafraîchir');
    refreshBtn.textContent = '⟳';

    toolbar.append(upBtn, pathEl, refreshBtn);

    // -- Liste --
    const list = document.createElement('div');
    list.className = 'files__list';
    list.setAttribute('role', 'listbox');
    list.setAttribute('aria-label', 'Contenu du dossier');
    list.tabIndex = 0;

    root.append(toolbar, list);

    const parentOf = (p: string): string | null => {
      if (p === '/' || p === '') return null;
      const idx = p.replace(/\/+$/, '').lastIndexOf('/');
      return idx <= 0 ? '/' : p.slice(0, idx);
    };

    const render = (): void => {
      if (destroyed) return;
      pathEl.textContent = current;
      upBtn.disabled = parentOf(current) === null;
      list.replaceChildren();

      const up = parentOf(current);
      if (up !== null) {
        const row = document.createElement('div');
        row.className = 'files__row files__row--up';
        row.setAttribute('role', 'option');
        row.tabIndex = -1;
        const ic = iconEl('chevron', 16);
        ic.style.transform = 'rotate(90deg)';
        const label = document.createElement('span');
        label.textContent = '..';
        row.append(ic, label);
        row.addEventListener('click', () => navigate(up));
        list.appendChild(row);
      }

      const sorted = [...entries].sort((a, b) => {
        if (a.kind !== b.kind) return a.kind === 'dir' ? -1 : 1;
        return a.name.localeCompare(b.name, 'fr');
      });

      if (sorted.length === 0) {
        const empty = document.createElement('div');
        empty.className = 'files__empty';
        empty.textContent = 'Dossier vide';
        list.appendChild(empty);
      }

      for (const e of sorted) {
        const row = document.createElement('div');
        row.className = 'files__row';
        row.setAttribute('role', 'option');
        row.tabIndex = 0;
        row.dataset.path = e.path;

        const ic = iconEl(e.kind === 'dir' ? 'folder' : 'file', 16);
        const name = document.createElement('span');
        name.className = 'files__name';
        name.textContent = e.name;
        const size = document.createElement('span');
        size.className = 'files__size';
        size.textContent = e.kind === 'dir' ? '' : formatSize(e.size);

        row.append(ic, name, size);

        const activate = (): void => {
          if (e.kind === 'dir') navigate(e.path);
          else openFile(e.path);
        };
        row.addEventListener('dblclick', activate);
        row.addEventListener('keydown', (ev) => {
          if (ev.key === 'Enter' || ev.key === ' ') { ev.preventDefault(); activate(); }
        });
        list.appendChild(row);
      }
    };

    const openFile = (path: string): void => {
      ctx.ui.open('editor', { path });
    };

    const navigate = async (path: string): Promise<void> => {
      if (destroyed) return;
      try {
        const st = await ctx.fs.stat(path);
        if (st.kind !== 'dir') return;
        current = path;
        watchCurrent();
        await refresh();
        ctx.ui.setTitle(`Fichiers — ${path}`);
      } catch (e) {
        ctx.ui.notify({ level: 'error', title: 'Explorateur', body: `Impossible d'ouvrir ${path}`, source: 'files' });
      }
    };

    const refresh = async (): Promise<void> => {
      if (destroyed) return;
      try {
        entries = await ctx.fs.list(current);
        render();
      } catch (e) {
        entries = [];
        render();
      }
    };

    upBtn.addEventListener('click', () => { const p = parentOf(current); if (p) void navigate(p); });
    refreshBtn.addEventListener('click', () => void refresh());

    // Watch : rafraîchissement débounce 250 ms sur les mutations du préfixe.
    watchCurrent();

    void refresh();

    return () => {
      destroyed = true;
      if (refreshTimer) clearTimeout(refreshTimer);
      unwatch?.();
      root.replaceChildren();
    };
  },
};

function formatSize(n: number): string {
  if (n < 1024) return `${n} o`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} Kio`;
  return `${(n / 1024 / 1024).toFixed(1)} Mio`;
}