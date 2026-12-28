/**
 * App Calculatrice — calcul local (aucun syscall). Grille de boutons +
 * clavier physique. Évaluation sans `eval` : machine à états simple
 * (opérateur unaire/binaire, pile d'opérandes) — sécurité + testabilité.
 */
import type { AppDefinition } from '../bridge/contract';

type Op = '+' | '-' | '*' | '/' | null;

interface CalcState {
  display: string;
  acc: number | null;
  op: Op;
  fresh: boolean; // prochain chiffre remplace l'affichage
}

function applyOp(a: number, b: number, op: Exclude<Op, null>): number | string {
  switch (op) {
    case '+': return a + b;
    case '-': return a - b;
    case '*': return a * b;
    case '/': return b === 0 ? 'Division par zéro' : a / b;
  }
}

function fmt(n: number): string {
  if (!Number.isFinite(n)) return 'Erreur';
  const r = Math.round(n * 1e10) / 1e10;
  return String(r);
}

export const calcApp: AppDefinition = {
  id: 'calc',
  title: 'Calculatrice',
  icon: 'calc',
  singleton: true,
  presentation: 'window',
  defaultSize: { w: 320, h: 460 },
  minSize: { w: 280, h: 400 },
  mount(root: HTMLElement): () => void {
    root.classList.add('app', 'app--calc');

    const display = document.createElement('output');
    display.className = 'calc__display';
    display.setAttribute('aria-live', 'polite');
    display.textContent = '0';

    const grid = document.createElement('div');
    grid.className = 'calc__grid';
    grid.setAttribute('role', 'group');
    grid.setAttribute('aria-label', 'Touches');

    const state: CalcState = { display: '0', acc: null, op: null, fresh: true };

    const render = (): void => { display.textContent = state.display; };

    const pressDigit = (d: string): void => {
      if (state.fresh || state.display === '0' || state.display === 'Erreur') {
        state.display = d;
        state.fresh = false;
      } else {
        if (state.display.replace(/[.-]/g, '').length >= 12) return; // garde 12 chiffres
        state.display = state.display === '0' && d === '0' ? '0' : state.display + d;
      }
      render();
    };

    const pressDot = (): void => {
      if (state.fresh) { state.display = '0.'; state.fresh = false; render(); return; }
      if (!state.display.includes('.')) { state.display += '.'; render(); }
    };

    const pressOp = (op: Exclude<Op, null>): void => {
      const cur = parseFloat(state.display);
      if (state.acc === null) {
        state.acc = cur;
      } else if (state.op && !state.fresh) {
        const r = applyOp(state.acc, cur, state.op);
        if (typeof r === 'string') { state.display = r; state.acc = null; state.op = null; state.fresh = true; render(); return; }
        state.acc = r;
        state.display = fmt(r);
      }
      state.op = op;
      state.fresh = true;
      render();
    };

    const pressEquals = (): void => {
      if (state.op === null || state.acc === null) return;
      const cur = parseFloat(state.display);
      const r = applyOp(state.acc, cur, state.op);
      state.display = typeof r === 'string' ? r : fmt(r);
      state.acc = null;
      state.op = null;
      state.fresh = true;
      render();
    };

    const pressClear = (): void => {
      state.display = '0'; state.acc = null; state.op = null; state.fresh = true;
      render();
    };

    const pressNegate = (): void => {
      const v = parseFloat(state.display);
      if (v !== 0) state.display = fmt(-v);
      render();
    };

    const pressPercent = (): void => {
      const v = parseFloat(state.display);
      state.display = fmt(v / 100);
      state.fresh = true;
      render();
    };

    const pressBackspace = (): void => {
      if (state.fresh) return;
      state.display = state.display.length > 1 ? state.display.slice(0, -1) : '0';
      if (state.display === '-') state.display = '0';
      render();
    };

    // Disposition (§ maquette calc) : C ± % / 7 8 9 * 4 5 6 - 1 2 3 + 0 . =
    const buttons: Array<[string, () => void, string?]> = [
      ['C', pressClear, 'calc__btn--fn'],
      ['±', pressNegate, 'calc__btn--fn'],
      ['%', pressPercent, 'calc__btn--fn'],
      ['÷', () => pressOp('/'), 'calc__btn--op'],
      ['7', () => pressDigit('7')], ['8', () => pressDigit('8')], ['9', () => pressDigit('9')],
      ['×', () => pressOp('*'), 'calc__btn--op'],
      ['4', () => pressDigit('4')], ['5', () => pressDigit('5')], ['6', () => pressDigit('6')],
      ['−', () => pressOp('-'), 'calc__btn--op'],
      ['1', () => pressDigit('1')], ['2', () => pressDigit('2')], ['3', () => pressDigit('3')],
      ['+', () => pressOp('+'), 'calc__btn--op'],
      ['0', () => pressDigit('0'), 'calc__btn--zero'],
      ['.', pressDot],
      ['=', pressEquals, 'calc__btn--eq'],
    ];

    for (const [label, fn, cls] of buttons) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'ds-btn calc__btn' + (cls ? ` ${cls}` : '');
      b.textContent = label;
      b.setAttribute('aria-label', label === '÷' ? 'Diviser' : label === '×' ? 'Multiplier' : label === '−' ? 'Soustraire' : label);
      b.addEventListener('click', fn);
      grid.appendChild(b);
    }

    root.append(display, grid);

    // Clavier physique (fenêtre focalisée).
    const onKey = (e: KeyboardEvent): void => {
      const k = e.key;
      if (/^[0-9]$/.test(k)) { pressDigit(k); }
      else if (k === '.' || k === ',') pressDot();
      else if (k === '+') pressOp('+');
      else if (k === '-') pressOp('-');
      else if (k === '*') pressOp('*');
      else if (k === '/') { e.preventDefault(); pressOp('/'); }
      else if (k === 'Enter' || k === '=') { e.preventDefault(); pressEquals(); }
      else if (k === 'Escape' || k.toLowerCase() === 'c') pressClear();
      else if (k === 'Backspace') pressBackspace();
      else if (k === '%') pressPercent();
      else return;
      e.preventDefault();
    };
    root.addEventListener('keydown', onKey as EventListener);
    window.setTimeout(() => grid.querySelector<HTMLButtonElement>('button')?.focus(), 50);

    return () => {
      root.removeEventListener('keydown', onKey as EventListener);
      root.replaceChildren();
    };
  },
};