/**
 * App Éditeur de texte — sauvegarde dans le FS via `ctx.fs.writeText`.
 * Ouvre `ctx.args.path` s'il existe ; sinon nouveau fichier non sauvegardé
 * (la sauvegarde demande un chemin via une invite inline).
 * Ctrl+S : sauvegarde. Indicateur « modifié » (●) dans la titlebar via ctx.ui.setTitle.
 *
 * Sécurité UI : contenu rendu via `textarea.value` / `textContent` uniquement.
 */
import type { AppContext, AppDefinition } from '../bridge/contract';

export const editorApp: AppDefinition = {
  id: 'editor',
  title: 'Éditeur',
  icon: 'editor',
  singleton: false,
  presentation: 'window',
  defaultSize: { w: 680, h: 460 },
  minSize: { w: 400, h: 260 },
  mount(root: HTMLElement, ctx: AppContext): () => void {
    root.classList.add('app', 'app--editor');

    let path: string | null = typeof ctx.args.path === 'string' ? ctx.args.path : null;
    let dirty = false;
    let destroyed = false;
    let loading = true;

    // -- Barre d'outils --
    const toolbar = document.createElement('div');
    toolbar.className = 'editor__toolbar';

    const saveBtn = document.createElement('button');
    saveBtn.type = 'button';
    saveBtn.className = 'ds-btn ds-btn--primary ds-btn--sm';
    saveBtn.textContent = 'Sauvegarder';
    saveBtn.setAttribute('aria-label', 'Sauvegarder (Ctrl+S)');

    const saveAsBtn = document.createElement('button');
    saveAsBtn.type = 'button';
    saveAsBtn.className = 'ds-btn ds-btn--ghost ds-btn--sm';
    saveAsBtn.textContent = 'Enregistrer sous…';

    const statusEl = document.createElement('span');
    statusEl.className = 'editor__status';

    const pathInput = document.createElement('input');
    pathInput.type = 'text';
    pathInput.className = 'editor__pathinput';
    pathInput.placeholder = '/home/user/nouveau.txt';
    pathInput.hidden = true;
    pathInput.setAttribute('aria-label', 'Chemin du fichier');

    toolbar.append(saveBtn, saveAsBtn, statusEl, pathInput);

    // -- Zone de texte --
    const ta = document.createElement('textarea');
    ta.className = 'editor__textarea';
    ta.spellcheck = false;
    ta.setAttribute('aria-label', 'Contenu du fichier');

    root.append(toolbar, ta);

    const setDirty = (d: boolean): void => {
      dirty = d;
      updateStatus();
    };

    const updateStatus = (): void => {
      if (destroyed) return;
      const name = path ? path.split('/').pop() : 'sans titre';
      const dirtyMark = dirty ? ' ●' : '';
      statusEl.textContent = `${name}${dirtyMark}`;
      ctx.ui.setTitle(`Éditeur — ${name}${dirtyMark}`);
      saveBtn.disabled = !dirty || loading;
    };

    const load = async (p: string): Promise<void> => {
      loading = true;
      try {
        const content = await ctx.fs.readText(p);
        ta.value = content;
        path = p;
        setDirty(false);
      } catch {
        ta.value = '';
        path = p; // fichier inexistant → sera créé à la sauvegarde
        setDirty(false);
      } finally {
        loading = false;
        updateStatus();
      }
    };

    const save = async (target?: string): Promise<void> => {
      const p = target ?? path;
      if (!p) { promptSaveAs(); return; }
      try {
        await ctx.fs.writeText(p, ta.value);
        path = p;
        setDirty(false);
        ctx.ui.notify({ level: 'info', title: 'Éditeur', body: `Sauvegardé : ${p}`, source: 'editor' });
      } catch (e) {
        ctx.ui.notify({ level: 'error', title: 'Éditeur', body: `Échec de la sauvegarde : ${(e as Error).message}`, source: 'editor' });
      }
    };

    const promptSaveAs = (): void => {
      pathInput.hidden = false;
      pathInput.value = path ?? '/home/user/';
      pathInput.focus();
      pathInput.select();
    };

    const commitSaveAs = (): void => {
      const p = pathInput.value.trim();
      pathInput.hidden = true;
      if (!p) return;
      void save(p);
    };

    saveBtn.addEventListener('click', () => void save());
    saveAsBtn.addEventListener('click', promptSaveAs);
    pathInput.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); commitSaveAs(); }
      if (e.key === 'Escape') { e.preventDefault(); pathInput.hidden = true; }
    });

    ta.addEventListener('input', () => setDirty(true));
    ta.addEventListener('keydown', (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
        e.preventDefault();
        e.stopPropagation(); // ne pas remonter au WM (Ctrl+W ferme la fenêtre)
        void save();
      }
      // Tab : insertion (accessibilité clavier).
      if (e.key === 'Tab' && !e.shiftKey) {
        e.preventDefault();
        const s = ta.selectionStart;
        const t = ta.selectionEnd;
        ta.value = ta.value.slice(0, s) + '  ' + ta.value.slice(t);
        ta.selectionStart = ta.selectionEnd = s + 2;
        setDirty(true);
      }
    });

    // Avertissement avant fermeture s'il y a des modifications non sauvées.
    const beforeClose = (): boolean => {
      if (dirty && !window.confirm('Modifications non sauvegardées — fermer quand même ?')) {
        return false;
      }
      return true;
    };
    // Hook de fermeture : le WM appelle onClose → on intercepte via capture keydown.
    const onKeyCapture = (e: KeyboardEvent): void => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'w') {
        if (!beforeClose()) e.stopImmediatePropagation();
      }
    };
    document.addEventListener('keydown', onKeyCapture, true);

    if (path) void load(path);
    else { loading = false; updateStatus(); window.setTimeout(() => ta.focus(), 50); }

    return () => {
      destroyed = true;
      document.removeEventListener('keydown', onKeyCapture, true);
      root.replaceChildren();
    };
  },
};