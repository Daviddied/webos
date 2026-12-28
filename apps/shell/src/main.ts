/**
 * WebOS Shell — point d'entrée (§5.10).
 *
 * Séquence : thème (miroir localStorage, anti-flash) → init hôte noyau
 * (verrou, stockage, boot+snapshot) → desktop DOM → registre d'apps → WM →
 * chrome (menubar/dock/menu démarrer/notifications/drawer) → restauration
 * session.json → boucle rAF.
 *
 * Perf : rendu DOM + CSS transform (pas de canvas), drag/resize coalescés rAF,
 * bundle shell ≤ 250 Kio gzip (le wasm est fetché séparément depuis public/).
 */
import './styles/tokens.css';
import './styles/base.css';
import './styles/shell.css';

import { KernelHost } from './bridge/kernel-host';
import { makeContext } from './bridge/context';
import type { AppDefinition, AppId } from './bridge/contract';
import { WindowManager } from './wm/wm';
import { SessionStore } from './state/session';
import { ThemeManager } from './chrome/theme';
import { Menubar } from './chrome/menubar';
import { Dock } from './chrome/dock';
import { StartMenu } from './chrome/startmenu';
import { NotificationCenter } from './chrome/notifications';
import { ConfirmDialog } from './chrome/confirm-dialog';
import { terminalApp } from './apps/terminal';
import { filesApp } from './apps/files';
import { editorApp } from './apps/editor';
import { calcApp } from './apps/calc';
import { settingsApp, registerSettingsHandlers } from './apps/settings';
import { assistantApp } from './apps/assistant';
import { SC_AGENT_CONFIRM } from './bridge/syscalls';
import { SHELL_VERSION } from './bridge/abi';

// ---------------------------------------------------------------------------
// Registre d'apps (§5.10.1 — jeu clos figé)
// ---------------------------------------------------------------------------

const REGISTRY: AppDefinition[] = [terminalApp, filesApp, editorApp, calcApp, settingsApp, assistantApp];
const registryMap = new Map<AppId, AppDefinition>(REGISTRY.map((d) => [d.id, d]));

// ---------------------------------------------------------------------------
// Boot
// ---------------------------------------------------------------------------

const bootEl = document.getElementById('boot-screen');
const bootStatus = document.getElementById('boot-status');

function setBootStatus(msg: string): void {
  if (bootStatus) bootStatus.textContent = msg;
}

async function boot(): Promise<void> {
  // 1. Thème immédiat (miroir localStorage — évite le flash).
  let themeInitial: { theme?: 'dark' | 'light' | 'auto'; reducedMotion?: boolean } = {};
  try {
    const raw = localStorage.getItem('webos.ui.theme');
    if (raw) themeInitial = JSON.parse(raw);
  } catch { /* defaults */ }
  const theme = new ThemeManager(themeInitial);
  theme.apply();

  // 2. Hôte noyau.
  const host = new KernelHost();
  let report;
  try {
    report = await host.init({
      onStatus: setBootStatus,
      onDegrade: (msg) => showBanner(msg, 'warn'),
      onWarning: (w) => showBanner(`Avertissement noyau : ${w}`, 'warn'),
    });
  } catch (e) {
    setBootStatus(`Échec du boot : ${(e as Error).message}`);
    if (bootEl) bootEl.classList.add('boot-screen--error');
    const errEl = document.getElementById('boot-error');
    if (errEl) { errEl.hidden = false; errEl.textContent = (e as Error).message; }
    console.error('[shell] boot échoué:', (e as Error).stack ?? String(e));
    return;
  }

  // 3. Session store (io = syscalls via hôte).
  const sessionStore = new SessionStore({
    readText: (p) => host.readTextFile(p),
    writeText: (p, c) => host.writeTextFile(p, c),
  });

  // 4. Settings → thème appliqué + reduced motion.
  const settings = await sessionStore.loadSettings();
  theme.set({ theme: settings.theme, reducedMotion: settings.reducedMotion });
  theme.onSettingsChange((s) => {
    void sessionStore.saveSettings(s);
  });
  registerSettingsHandlers({
    onSettingsChange: (s) => theme.set({ theme: s.theme, reducedMotion: s.reducedMotion }),
  });

  // 5. Desktop DOM — slots prédéfinis dans index.html.
  const desktop = document.getElementById('desktop')!;
  desktop.hidden = false;

  const windowLayer = document.getElementById('window-layer')!;
  const snapPreview = document.getElementById('snap-preview')!;
  const menubarSlot = document.getElementById('menubar-slot')!;
  const dockSlot = document.getElementById('dock-slot')!;
  const overlaySlot = document.getElementById('overlay-slot')!;
  const toastSlot = document.getElementById('toast-slot')!;

  // Couche drawer (ajoutée : pas de slot dédié dans index.html).
  const drawerLayer = document.createElement('div');
  drawerLayer.className = 'drawer-layer';
  desktop.appendChild(drawerLayer);

  // 6. Notifications + centre.
  const notifications = new NotificationCenter({
    onUnreadChange: (n) => menubar?.setUnread(n),
  });
  toastSlot.appendChild(notifications.toastLayer);
  overlaySlot.appendChild(notifications.panel);

  // 7. WM. (wmRef : référence pré-déclarée pour la fabrique de contexte —
  // éviter la circularité d'inférence TS.)
  let wmRef: WindowManager;
  const wm: WindowManager = new WindowManager({
    layer: windowLayer,
    snapPreview,
    registry: registryMap,
    createContext: (appId, windowId, args) => makeContext({ host, wm: wmRef, theme, notifications }, appId, windowId, args),
    onChange: () => {
      sessionStore.markDirty({
        ...sessionStore.session,
        windows: wm.serialize(),
        focused: wm.focused(),
      });
      dock?.refresh();
    },
    onToggleStartMenu: () => startMenu?.toggle(),
  });
  wmRef = wm;

  // 8. Chrome.
  const menubar = new Menubar({
    onStartToggle: () => startMenu.toggle(),
    onThemeToggle: () => {
      const next = theme.resolved === 'dark' ? 'light' : 'dark';
      theme.set({ theme: next });
      menubar.setThemeIcon(theme.resolved);
    },
    onNotificationsToggle: () => notifications.toggle(),
  });
  menubar.setThemeIcon(theme.resolved);
  menubarSlot.appendChild(menubar.el);

  const startMenu = new StartMenu({
    registry: REGISTRY,
    onLaunch: (appId) => launchApp(appId),
  });
  overlaySlot.appendChild(startMenu.el);

  const dock = new Dock({
    registry: REGISTRY,
    onLaunch: (appId) => launchApp(appId),
    counts: () => {
      const m = new Map<AppId, number>();
      for (const def of REGISTRY) m.set(def.id, wm.byApp(def.id).length);
      return m;
    },
  });
  dockSlot.appendChild(dock.el);
  dock.refresh();

  // 9. Drawer assistant (placeholder — runtime t_0418cf73).
  const drawer = createDrawer(drawerLayer, assistantApp, (appId, windowId, args) =>
    makeContext({ host, wm: wmRef, theme, notifications }, appId, windowId, args));

  // 10. Dialogue F-16 (shell seul à appeler agent_confirm).
  const confirmDialog = new ConfirmDialog({
    onDecision: (callId, approved) => {
      host.syscall(SC_AGENT_CONFIRM, { call_id: callId, approved });
    },
  });
  overlaySlot.appendChild(confirmDialog.el);

  // 11. Routage bus → chrome.
  host.on('ui.notify', (_t, payload) => {
    const n = payload as { level: 'info' | 'warn' | 'error'; title: string; body?: string; source?: string };
    if (n && typeof n.title === 'string') notifications.push(n);
  });
  host.on('ui.open_app', (_t, payload) => {
    const p = payload as { app?: AppId; args?: Record<string, unknown> };
    if (p?.app && registryMap.has(p.app)) launchApp(p.app, p.args ?? {});
  });
  host.on('agent.confirm.requested', (_t, payload) => {
    confirmDialog.show(payload as never);
  });

  // 12. Raccourcis globaux.
  window.addEventListener('keydown', (e) => {
    const mod = e.metaKey || e.ctrlKey;
    if (mod && e.key === '/') {
      e.preventDefault();
      drawer.toggle();
    }
  });

  // 13. Restauration session (§5.10.3).
  const session = await sessionStore.loadSession();
  for (const w of session.windows) {
    if (!registryMap.has(w.app)) continue; // app retirée du registre → ignorée
    wm.open(w.app, w.args ?? {}, w);
  }
  if (session.focused && wm.get(session.focused)) wm.focus(session.focused);
  if (session.drawer?.open) drawer.show();

  // 14. Bannieres état (read-only / ephemere).
  if (host.readOnly) showBanner('Autre onglet écrit le même stockage — session lecture seule.', 'warn');
  if (host.ephemeral) showBanner('Persistance indisponible (mémoire seule) — l\'état ne survivra pas au rechargement.', 'error');

  // 15. Boucle noyau + flush unload.
  host.startLoop();
  window.addEventListener('pagehide', () => {
    sessionStore.flush();
    host.flushForUnload();
  });
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'hidden') {
      sessionStore.flush();
      host.flushForUnload();
    }
  });

  // 16. Masquer l'écran de boot.
  if (bootEl) {
    bootEl.classList.add('boot-screen--done');
    window.setTimeout(() => { bootEl.hidden = true; }, 350);
  }

  // 17. Hooks perf/tests (notes de perf + acceptance).
  (window as unknown as Record<string, unknown>).__webos = {
    version: SHELL_VERSION,
    kernel: host.kernelVersion(),
    report,
    perf: () => ({
      p95_ms: host.perf.p95(),
      fps: host.perf.fps(),
      work_p95_ms: host.perfWork.p95(),
      windows: wm.count(),
    }),
    /** Remet à zéro le compteur de coût de frame (mesures ciblées). */
    resetWork: () => host.perfWork.reset(),
    open: (appId: AppId, args?: Record<string, unknown>) => launchApp(appId, args),
    wm,
    host,
    notifications,
  };

  // Premier lancement sans session : ouvrir le terminal (accueil).
  if (session.windows.length === 0) {
    wm.open('terminal');
  }
}

/** Ouvre/focalise une app (dock, menu démarrer, ui.open_app). */
function launchApp(appId: AppId, args: Record<string, unknown> = {}): void {
  const w = (window as unknown as { __webos?: { wm: WindowManager } }).__webos;
  if (!w) return;
  const def = registryMap.get(appId);
  if (!def) return;
  if (def.presentation === 'drawer') {
    // drawer géré séparément (toggle)
    document.dispatchEvent(new CustomEvent('webos:drawer-toggle', { detail: { appId } }));
    return;
  }
  w.wm.open(appId, args);
}

// ---------------------------------------------------------------------------
// Drawer minimal (assistant) — glisse depuis la droite, z drawer (800)
// ---------------------------------------------------------------------------

interface DrawerHandle {
  show(): void;
  hide(): void;
  toggle(): void;
  get isOpen(): boolean;
}

function createDrawer(
  layer: HTMLElement,
  def: AppDefinition,
  makeCtx: (appId: AppId, windowId: string, args: Record<string, unknown>) => ReturnType<typeof makeContext>,
): DrawerHandle {
  const panel = document.createElement('aside');
  panel.className = 'ds-drawer';
  panel.hidden = true;
  panel.setAttribute('role', 'complementary');
  panel.setAttribute('aria-label', def.title);

  // L'app assistant fournit son propre en-tête (composant assistant-drawer :
  // titre + état + onglets + fermeture) ; les autres drawers gardent le chrome
  // générique du shell.
  if (def.id !== 'assistant') {
    const header = document.createElement('div');
    header.className = 'ds-drawer__header';
    const title = document.createElement('span');
    title.className = 'ds-drawer__title';
    title.textContent = def.title;
    const closeBtn = document.createElement('button');
    closeBtn.type = 'button';
    closeBtn.className = 'ds-drawer__close';
    closeBtn.setAttribute('aria-label', 'Fermer le tiroir');
    closeBtn.textContent = '×';
    closeBtn.addEventListener('click', () => {
      document.dispatchEvent(new CustomEvent('webos:drawer-close', { detail: { appId: def.id } }));
    });
    header.append(title, closeBtn);
    panel.append(header);
  }

  const body = document.createElement('div');
  body.className = 'ds-drawer__body';

  panel.append(body);
  layer.appendChild(panel);

  let mounted = false;
  let isOpen = false;

  const mount = (): void => {
    if (mounted) return;
    mounted = true;
    const ctx = makeCtx(def.id, 'drawer_assistant', {});
    // Le drawer vit toute la session : unmount non appelé (pas de destroy).
    try { def.mount(body, ctx); } catch (e) { console.error('[drawer] mount', e); }
  };

  const show = (): void => {
    if (isOpen) return;
    isOpen = true;
    mount();
    panel.hidden = false;
    void panel.offsetWidth; // reflow → transition d'entrée
    panel.classList.add('ds-drawer--open');
  };
  const hide = (): void => {
    if (!isOpen) return;
    isOpen = false;
    panel.classList.remove('ds-drawer--open');
    window.setTimeout(() => { if (!isOpen) panel.hidden = true; }, 220);
  };
  const toggle = (): void => { if (isOpen) hide(); else show(); };

  document.addEventListener('webos:drawer-close', ((e: CustomEvent) => {
    if (e.detail?.appId === def.id) hide();
  }) as EventListener);
  document.addEventListener('keydown', (e) => {
    // Échap : ferme le drawer sauf si une superposition (menu/modale) est ouverte.
    if (e.key === 'Escape' && isOpen &&
        !document.querySelector('.ds-startmenu:not([hidden]), .ds-modal:not([hidden]), .ds-notifpanel:not([hidden])')) {
      hide();
    }
  });
  document.addEventListener('webos:drawer-toggle', ((e: CustomEvent) => {
    if (e.detail?.appId === def.id) toggle();
  }) as EventListener);

  return { show, hide, toggle, get isOpen() { return isOpen; } };
}

// ---------------------------------------------------------------------------
// Bannière utilisateur (dégradations, avertissements)
// ---------------------------------------------------------------------------

let bannerTimer = 0;
function showBanner(msg: string, level: 'warn' | 'error'): void {
  let el = document.getElementById('shell-banner');
  if (!el) {
    el = document.createElement('div');
    el.id = 'shell-banner';
    el.className = 'shell-banner';
    el.setAttribute('role', 'status');
    document.body.appendChild(el);
  }
  el.textContent = msg;
  el.dataset.level = level;
  el.hidden = false;
  if (bannerTimer) clearTimeout(bannerTimer);
  bannerTimer = window.setTimeout(() => { el!.hidden = true; }, 8000);
}

// ---------------------------------------------------------------------------
// Go
// ---------------------------------------------------------------------------

void boot();