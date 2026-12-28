/**
 * Persistance de la session UI (§5.10.3) — position/taille des fenêtres,
 * apps ouvertes, thème, drawer → restaurés au rechargement.
 *
 * Mécanique : les fichiers `/system/ui/session.json` et `/system/ui/settings.json`
 * sont écrits via syscalls fs (donc persistés dans le snapshot du noyau, §5.7.5).
 * En plus, un miroir `localStorage` (lecture synchrone) évite le flash de thème
 * au démarrage et permet une restauration même si le boot noyau échoue.
 * Décision additive documentée dans le compte rendu (carte t_63780a2f).
 *
 * Schémas (§5.10.3) :
 *   session.json  = { version: 1, windows: [...], focused, drawer: {open,minimized}, updatedAt }
 *   settings.json = { version: 1, theme: 'dark'|'light'|'auto', reducedMotion?: boolean }
 * (`auto_approve` non persisté — règle §5.10.3 ; `api_key` uniquement en
 *  localStorage `webos.llm_key.<provider>` — propriété t_0418cf73.)
 */
import type { RestoreWindow } from '../wm/wm';
import type { AppId } from '../bridge/contract';

export interface DrawerState { open: boolean; minimized: boolean }

export interface SessionState {
  version: 1;
  windows: RestoreWindow[];
  /** focused = window id (string) ; drawer = état du tiroir agent. */
  focused: string | null;
  drawer: DrawerState;
  updatedAt: number;
}

export interface SettingsState {
  version: 1;
  theme: 'dark' | 'light' | 'auto';
  reducedMotion?: boolean;
}

export const SESSION_PATH = '/system/ui/session.json';
export const SETTINGS_PATH = '/system/ui/settings.json';
const LS_SESSION = 'webos.ui.session';
const LS_THEME = 'webos.ui.theme';

/** Session vide (premier boot). */
export function emptySession(): SessionState {
  return { version: 1, windows: [], focused: null, drawer: { open: false, minimized: false }, updatedAt: Date.now() };
}

/** Settings par défaut (thème système). */
export function defaultSettings(): SettingsState {
  const prefersLight = typeof matchMedia === 'function' && matchMedia('(prefers-color-scheme: light)').matches;
  return { version: 1, theme: prefersLight ? 'light' : 'dark' };
}

/**
 * Lecteur/écrivain de session. `io` fournit readText/writeText (syscalls) ;
 * si absents (tests node), seul le miroir localStorage/memory est utilisé.
 */
export class SessionStore {
  private io: {
    readText(path: string): Promise<string>;
    writeText(path: string, content: string): Promise<void>;
  } | null;
  private memSession: SessionState = emptySession();
  private memSettings: SettingsState = defaultSettings();
  private debounceTimer = 0;
  private pendingDirty = false;

  constructor(io: { readText(path: string): Promise<string>; writeText(path: string, content: string): Promise<void> } | null) {
    this.io = io;
  }

  // -------------------------------------------------------------------------
  // Settings / thème
  // -------------------------------------------------------------------------

  /** Lit les settings : localStorage (sync) d'abord, puis VFS si disponible. */
  async loadSettings(): Promise<SettingsState> {
    // 1. Miroir localStorage (instantané, anti-flash).
    try {
      const raw = localStorage.getItem(LS_THEME);
      if (raw) {
        const parsed = JSON.parse(raw) as SettingsState;
        if (parsed && parsed.version === 1 && ['dark', 'light', 'auto'].includes(parsed.theme)) {
          this.memSettings = parsed;
        }
      }
    } catch { /* miroir corrompu → defaults */ }
    // 2. VFS (source de vérité après boot noyau).
    if (this.io) {
      try {
        const raw = await this.io.readText(SETTINGS_PATH);
        const parsed = JSON.parse(raw) as SettingsState;
        if (parsed && parsed.version === 1 && ['dark', 'light', 'auto'].includes(parsed.theme)) {
          this.memSettings = parsed;
          this.persistThemeMirror();
        }
      } catch { /* absent ou illisible → miroir/defaults */ }
    }
    return this.memSettings;
  }

  /** Écrit les settings (miroir sync + VFS async best-effort). */
  async saveSettings(s: SettingsState): Promise<void> {
    this.memSettings = s;
    this.persistThemeMirror();
    if (this.io) {
      try { await this.io.writeText(SETTINGS_PATH, JSON.stringify(s, null, 2)); } catch (e) { console.warn('[session] settings non persistés', e); }
    }
  }

  private persistThemeMirror(): void {
    try { localStorage.setItem(LS_THEME, JSON.stringify(this.memSettings)); } catch { /* quota */ }
  }

  get settings(): SettingsState { return this.memSettings; }

  // -------------------------------------------------------------------------
  // Session (fenêtres)
  // -------------------------------------------------------------------------

  /** Charge la session : VFS d'abord, miroir localStorage en repli. */
  async loadSession(): Promise<SessionState> {
    if (this.io) {
      try {
        const raw = await this.io.readText(SESSION_PATH);
        const parsed = this.validateSession(JSON.parse(raw));
        if (parsed) {
          this.memSession = parsed;
          this.persistMirror();
          return parsed;
        }
      } catch { /* absent/corrompu → miroir */ }
    }
    try {
      const raw = localStorage.getItem(LS_SESSION);
      if (raw) {
        const parsed = this.validateSession(JSON.parse(raw));
        if (parsed) { this.memSession = parsed; return parsed; }
      }
    } catch { /* miroir corrompu */ }
    this.memSession = emptySession();
    return this.memSession;
  }

  /** Marque la session comme sale (persist débounce 300 ms). */
  markDirty(session: SessionState): void {
    this.memSession = { ...session, updatedAt: Date.now() };
    this.pendingDirty = true;
    if (this.debounceTimer) clearTimeout(this.debounceTimer);
    this.debounceTimer = window.setTimeout(() => this.flush(), 300);
  }

  /** Flush immédiat (avant unload / après mutation forte). */
  flush(): void {
    if (this.debounceTimer) { clearTimeout(this.debounceTimer); this.debounceTimer = 0; }
    this.persistMirror();
    if (this.io && this.pendingDirty) {
      this.pendingDirty = false;
      try {
        // Écriture synchrone best-effort : les syscalls sont synchrones,
        // mais writeText est async (chunks) — on lance et on espère le drain
        // pagehide (l'autosync 500 ms du noyau couvre les mutations VFS).
        void this.io.writeText(SESSION_PATH, JSON.stringify(this.memSession, null, 2))
          .catch((e) => console.warn('[session] session non persistée', e));
      } catch (e) {
        console.warn('[session] flush échoué', e);
      }
    }
  }

  private persistMirror(): void {
    try { localStorage.setItem(LS_SESSION, JSON.stringify(this.memSession)); } catch { /* quota */ }
  }

  get session(): SessionState { return this.memSession; }

  /** Validation défensive d'un session.json (forme §5.10.3 + tolérance). */
  private validateSession(v: unknown): SessionState | null {
    if (!v || typeof v !== 'object') return null;
    const o = v as Record<string, unknown>;
    if (o.version !== 1 || !Array.isArray(o.windows)) return null;
    const windows = (o.windows as unknown[]).filter((w): w is RestoreWindow => {
      if (!w || typeof w !== 'object') return false;
      const ww = w as Record<string, unknown>;
      return typeof ww.id === 'string' && typeof ww.app === 'string';
    });
    const drawer = (o.drawer && typeof o.drawer === 'object')
      ? { open: !!(o.drawer as Record<string, unknown>).open, minimized: !!(o.drawer as Record<string, unknown>).minimized }
      : { open: false, minimized: false };
    return {
      version: 1,
      windows,
      focused: typeof o.focused === 'string' ? o.focused : null,
      drawer,
      updatedAt: typeof o.updatedAt === 'number' ? o.updatedAt : Date.now(),
    };
  }
}

/** Apps connues (filtre de restauration — une app retirée du registre est ignorée). */
export const KNOWN_APPS: readonly AppId[] = ['terminal', 'files', 'editor', 'calc', 'settings', 'assistant'];