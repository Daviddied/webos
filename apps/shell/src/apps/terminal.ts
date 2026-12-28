/**
 * App Terminal — REPL branché sur `ctx.term.exec` (syscall 0x60, synchrone).
 * Commandes fournies par le noyau : help, ls, cd, pwd, cat, echo, mkdir,
 * touch, rm, ps, kill, uptime, df, tree.
 *
 * Sécurité UI (§5.10.1) : toute sortie est rendue via `textContent`, jamais
 * innerHTML. L'état (cwd, historique) est local à la fenêtre ; rien n'est
 * stocké en localStorage (règle d'or §5.10.1).
 */
import type { AppContext, AppDefinition } from '../bridge/contract';

export const terminalApp: AppDefinition = {
  id: 'terminal',
  title: 'Terminal',
  icon: 'terminal',
  singleton: false,
  presentation: 'window',
  defaultSize: { w: 640, h: 420 },
  minSize: { w: 360, h: 220 },
  mount(root: HTMLElement, ctx: AppContext): () => void {
    root.classList.add('app', 'app--terminal');

    const screen = document.createElement('div');
    screen.className = 'term__screen';
    screen.setAttribute('role', 'log');
    screen.setAttribute('aria-live', 'polite');

    const line = document.createElement('div');
    line.className = 'term__line';

    const prompt = document.createElement('span');
    prompt.className = 'term__prompt';

    const input = document.createElement('input');
    input.className = 'term__input';
    input.type = 'text';
    input.setAttribute('aria-label', 'Commande');
    input.setAttribute('autocomplete', 'off');
    input.setAttribute('autocapitalize', 'off');
    input.spellcheck = false;

    line.append(prompt, input);
    root.append(screen, line);

    let cwd = '/home/user';
    const history: string[] = [];
    let histIdx = -1;
    let destroyed = false;

    const setPrompt = (): void => {
      prompt.textContent = `user@webos:${cwd}$`;
    };
    setPrompt();

    const write = (text: string, cls?: string): void => {
      const div = document.createElement('div');
      div.className = 'term__out' + (cls ? ` term__out--${cls}` : '');
      div.textContent = text;
      screen.appendChild(div);
      // Trim pour limiter la croissance DOM (garde-fou perf).
      while (screen.childElementCount > 500) screen.removeChild(screen.firstChild!);
      screen.scrollTop = screen.scrollHeight;
    };

    write('WebOS terminal — noyau WASM. Tapez `help` pour la liste des commandes.', 'dim');

    const run = (raw: string): void => {
      const cmdLine = raw.trim();
      write(`user@webos:${cwd}$ ${cmdLine}`, 'cmd');
      if (!cmdLine) return;
      history.push(cmdLine);
      histIdx = history.length;
      const res = ctx.term.exec(cmdLine, cwd);
      if (res.stdout) write(res.stdout);
      if (res.stderr) write(res.stderr, 'err');
      if (typeof res.cwd === 'string' && res.cwd.startsWith('/')) cwd = res.cwd;
      setPrompt();
    };

    const onKey = (e: KeyboardEvent): void => {
      if (destroyed) return;
      if (e.key === 'Enter') {
        e.preventDefault();
        run(input.value);
        input.value = '';
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        if (history.length === 0) return;
        histIdx = Math.max(0, histIdx - 1);
        input.value = history[histIdx] ?? '';
      } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        if (history.length === 0) return;
        histIdx = Math.min(history.length, histIdx + 1);
        input.value = histIdx >= history.length ? '' : history[histIdx];
      } else if (e.key === 'l' && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        screen.replaceChildren();
        write('Écran effacé (Ctrl+L).', 'dim');
      }
    };

    input.addEventListener('keydown', onKey);
    // Clic n'importe où dans la fenêtre → focus input (sauf sélection).
    const onFocusClick = (e: MouseEvent): void => {
      const sel = window.getSelection();
      if (sel && sel.type === 'Range') return;
      if (!(e.target as HTMLElement).closest('input,button,a')) input.focus();
    };
    root.addEventListener('click', onFocusClick);
    // Focus auto au montage.
    window.setTimeout(() => input.focus(), 50);

    return () => {
      destroyed = true;
      input.removeEventListener('keydown', onKey);
      root.removeEventListener('click', onFocusClick);
      root.replaceChildren();
    };
  },
};