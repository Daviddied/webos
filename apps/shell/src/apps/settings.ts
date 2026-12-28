/**
 * App Paramètres — thème sombre/clair/auto persisté (settings.json §5.10.3),
 * mouvement réduit, à propos. Le thème est appliqué instantanément via
 * `data-theme` sur <html> + miroir localStorage (anti-flash au boot).
 */
import type { AppContext, AppDefinition } from '../bridge/contract';
import type { SettingsState } from '../state/session';

export interface SettingsHandlers {
  onSettingsChange(s: SettingsState): void;
}

let handlers: SettingsHandlers | null = null;

/** Enregistre les handlers (injectés par main.ts au montage du registre). */
export function registerSettingsHandlers(h: SettingsHandlers): void {
  handlers = h;
}

export const settingsApp: AppDefinition = {
  id: 'settings',
  title: 'Paramètres',
  icon: 'settings',
  singleton: true,
  presentation: 'window',
  defaultSize: { w: 520, h: 440 },
  minSize: { w: 380, h: 300 },
  mount(root: HTMLElement, ctx: AppContext): () => void {
    root.classList.add('app', 'app--settings');

    const scroll = document.createElement('div');
    scroll.className = 'settings__scroll';

    // -- Section thème --
    const themeSection = section('Apparence');
    const themeGroup = document.createElement('div');
    themeGroup.className = 'settings__radios';
    themeGroup.setAttribute('role', 'radiogroup');
    themeGroup.setAttribute('aria-label', 'Thème');

    const modes: Array<{ value: SettingsState['theme']; label: string }> = [
      { value: 'dark', label: 'Sombre' },
      { value: 'light', label: 'Clair' },
      { value: 'auto', label: 'Système' },
    ];
    const radios: HTMLButtonElement[] = [];
    for (const m of modes) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'ds-btn ds-btn--ghost settings__radio';
      b.setAttribute('role', 'radio');
      b.setAttribute('aria-checked', 'false');
      b.dataset.theme = m.value;
      b.textContent = m.label;
      b.addEventListener('click', () => void setTheme(m.value));
      themeGroup.appendChild(b);
      radios.push(b);
    }
    themeSection.append(themeGroup, hint('Le thème est persisté (settings.json) et appliqué instantanément.'));

    // -- Section mouvement --
    const motionSection = section('Mouvement');
    const motionLabel = document.createElement('label');
    motionLabel.className = 'settings__check';
    const motionInput = document.createElement('input');
    motionInput.type = 'checkbox';
    const motionText = document.createElement('span');
    motionText.textContent = 'Réduire les animations (respecte prefers-reduced-motion)';
    motionLabel.append(motionInput, motionText);
    motionSection.appendChild(motionLabel);

    // -- Section à propos --
    const aboutSection = section('À propos');
    const aboutList = document.createElement('dl');
    aboutList.className = 'settings__about';
    const rows: Array<[string, string]> = [
      ['WebOS Shell', '0.1.0'],
      ['Noyau', ctx.term.exec('uptime', '/').exit_code === 0 ? 'WASM ABI v1' : '?'],
      ['Architecture', 'microkernel + WASM (t_4bb3ee21)'],
      ['Design', 'Aurora Shell (t_d3b006bc)'],
    ];
    for (const [k, v] of rows) {
      const dt = document.createElement('dt'); dt.textContent = k;
      const dd = document.createElement('dd'); dd.textContent = v;
      aboutList.append(dt, dd);
    }
    aboutSection.appendChild(aboutList);

    scroll.append(themeSection, motionSection, aboutSection);
    root.appendChild(scroll);

    function section(title: string): HTMLElement {
      const s = document.createElement('section');
      s.className = 'settings__section';
      const h = document.createElement('h3');
      h.className = 'settings__title';
      h.textContent = title;
      s.appendChild(h);
      return s;
    }
    function hint(text: string): HTMLElement {
      const p = document.createElement('p');
      p.className = 'settings__hint';
      p.textContent = text;
      return p;
    }

    const setTheme = async (mode: SettingsState['theme']): Promise<void> => {
      const s: SettingsState = { ...(handlers ? currentSettings() : { version: 1, theme: mode }), theme: mode };
      handlers?.onSettingsChange(s);
      syncRadios(mode);
    };

    let current: SettingsState = { version: 1, theme: 'dark' };
    const currentSettings = (): SettingsState => current;

    const syncRadios = (mode: string): void => {
      for (const r of radios) {
        const on = r.dataset.theme === mode;
        r.setAttribute('aria-checked', on ? 'true' : 'false');
        r.classList.toggle('ds-btn--primary', on);
      }
    };

    // État initial depuis le ctx (theme.mode reflète le thème appliqué).
    current = { version: 1, theme: ctx.theme.mode };
    syncRadios(ctx.theme.mode);
    motionInput.checked = document.documentElement.dataset.reducedMotion === 'true';
    motionInput.addEventListener('change', () => {
      document.documentElement.dataset.reducedMotion = motionInput.checked ? 'true' : 'false';
      if (handlers) {
        handlers.onSettingsChange({ ...current, reducedMotion: motionInput.checked });
      }
    });

    return () => {
      root.replaceChildren();
    };
  },
};