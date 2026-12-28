/**
 * Gestion du thème sombre/clair (persisté, §5.10.3) — tokens via
 * `data-theme` sur <html> (convention SPEC-COMPONENTS §1).
 *
 * - applique instantanément + miroir localStorage (anti-flash) ;
 * - mode 'auto' : suit `prefers-color-scheme` (listener change) ;
 * - `reducedMotion` : attribut `data-reduced-motion` (CSS coupe les animations).
 */
import type { SettingsState } from '../state/session';

export type ThemeMode = SettingsState['theme'];
export type ResolvedTheme = 'dark' | 'light';

export class ThemeManager {
  private settings: SettingsState;
  private onChange: ((s: SettingsState) => void) | null = null;
  private media: MediaQueryList | null = null;
  private mediaHandler: ((e: MediaQueryListEvent) => void) | null = null;

  constructor(initial?: Partial<SettingsState>) {
    this.settings = { version: 1, theme: 'dark', ...initial };
  }

  /** Applique le thème courant au document. */
  apply(): ResolvedTheme {
    const resolved = this.resolve();
    document.documentElement.dataset.theme = resolved;
    if (this.settings.reducedMotion) {
      document.documentElement.dataset.reducedMotion = 'true';
    } else {
      delete document.documentElement.dataset.reducedMotion;
    }
    return resolved;
  }

  resolve(): ResolvedTheme {
    if (this.settings.theme === 'auto') {
      if (typeof matchMedia !== 'function') return 'dark';
      return matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
    }
    return this.settings.theme;
  }

  get mode(): ThemeMode { return this.settings.theme; }
  get resolved(): ResolvedTheme { return this.resolve(); }
  get all(): SettingsState { return { ...this.settings }; }

  /** Change le thème (ou le mouvement réduit) et notifie. */
  set(patch: Partial<SettingsState>): void {
    this.settings = { ...this.settings, ...patch, version: 1 };
    this.apply();
    this.watchAuto();
    this.onChange?.(this.settings);
  }

  onSettingsChange(cb: (s: SettingsState) => void): void {
    this.onChange = cb;
  }

  /** Suit les changements système en mode auto. */
  private watchAuto(): void {
    if (this.settings.theme !== 'auto') {
      if (this.media && this.mediaHandler) this.media.removeEventListener('change', this.mediaHandler);
      this.mediaHandler = null;
      return;
    }
    if (typeof matchMedia !== 'function') return;
    if (!this.media) this.media = matchMedia('(prefers-color-scheme: light)');
    if (!this.mediaHandler) {
      this.mediaHandler = () => { this.apply(); this.onChange?.(this.settings); };
      this.media.addEventListener('change', this.mediaHandler);
    }
  }

  /** Instantané des tokens CSS courants (pour AppContext.theme.tokens). */
  tokens(): Record<string, string> {
    const cs = getComputedStyle(document.documentElement);
    const names = [
      '--color-bg-base', '--color-bg-surface', '--color-bg-elevated',
      '--color-text-primary', '--color-text-secondary', '--color-text-muted',
      '--color-accent', '--color-accent-hover', '--color-success',
      '--color-warning', '--color-danger', '--color-focus-ring',
      '--color-border', '--space-1', '--space-2', '--space-3', '--space-4',
      '--radius-sm', '--radius-md', '--radius-lg',
      '--font-mono', '--font-sans',
    ];
    const out: Record<string, string> = {};
    for (const n of names) {
      const v = cs.getPropertyValue(n).trim();
      if (v) out[n] = v;
    }
    return out;
  }
}