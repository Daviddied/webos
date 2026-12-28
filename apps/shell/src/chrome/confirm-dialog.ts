/**
 * Dialogue de confirmation F-16 (§5.8, §5.10.1) — rendu par la couche shell,
 * déclenché par l'événement bus `agent.confirm.requested`. SEUL le shell
 * appelle `agent.confirm` (0x53) : aucune app ne peut approuver un appel.
 *
 * Structure base.css : `.ds-modal-backdrop` > `.ds-modal` (panneau) avec
 * `__title`, `__body`, `__actions`. Piège de focus, Échap = refus.
 */
import type { AgentConfirmRequest } from '../bridge/contract';

export interface ConfirmDialogOptions {
  /** Appelle agent_confirm (0x53) — câblé sur le syscall par main.ts. */
  onDecision(callId: number, approved: boolean): void;
}

export class ConfirmDialog {
  readonly el: HTMLElement;
  private opts: ConfirmDialogOptions;
  private current: AgentConfirmRequest | null = null;
  private previouslyFocused: HTMLElement | null = null;
  private keyHandler: ((e: KeyboardEvent) => void) | null = null;
  private descEl: HTMLElement;
  private toolEl: HTMLElement;
  private argsEl: HTMLElement;
  private effectBadge: HTMLElement;
  private cancelBtn: HTMLButtonElement;

  constructor(opts: ConfirmDialogOptions) {
    this.opts = opts;

    // Backdrop (base.css : inset 0, grid center, z-modal).
    this.el = document.createElement('div');
    this.el.className = 'ds-modal-backdrop';
    this.el.hidden = true;
    this.el.setAttribute('role', 'alertdialog');
    this.el.setAttribute('aria-modal', 'true');
    this.el.setAttribute('aria-labelledby', 'confirm-title');

    const panel = document.createElement('div');
    panel.className = 'ds-modal';

    const title = document.createElement('h2');
    title.className = 'ds-modal__title';
    title.id = 'confirm-title';
    title.textContent = 'Confirmation requise';

    const body = document.createElement('div');
    body.className = 'ds-modal__body';

    this.descEl = document.createElement('p');
    this.descEl.className = 'ds-modal__desc';

    const toolRow = document.createElement('div');
    toolRow.className = 'ds-confirm__toolrow';
    const toolLabel = document.createElement('span');
    toolLabel.className = 'ds-confirm__label';
    toolLabel.textContent = 'Outil :';
    this.toolEl = document.createElement('code');
    this.toolEl.className = 'ds-confirm__tool';
    toolRow.append(toolLabel, this.toolEl);

    this.argsEl = document.createElement('pre');
    this.argsEl.className = 'ds-confirm__args ds-scroll';

    const effectRow = document.createElement('div');
    effectRow.className = 'ds-confirm__effectrow';
    const effectLabel = document.createElement('span');
    effectLabel.className = 'ds-confirm__label';
    effectLabel.textContent = "Classe d'effet :";
    this.effectBadge = document.createElement('span');
    this.effectBadge.className = 'ds-badge';
    effectRow.append(effectLabel, this.effectBadge);

    body.append(this.descEl, toolRow, this.argsEl, effectRow);

    const actions = document.createElement('div');
    actions.className = 'ds-modal__actions';
    const cancel = document.createElement('button');
    cancel.type = 'button';
    cancel.className = 'ds-btn ds-btn--ghost';
    cancel.textContent = 'Annuler';
    cancel.addEventListener('click', () => this.decide(false));
    const confirm = document.createElement('button');
    confirm.type = 'button';
    confirm.className = 'ds-btn ds-btn--danger';
    confirm.textContent = 'Confirmer';
    confirm.addEventListener('click', () => this.decide(true));
    actions.append(cancel, confirm);
    this.cancelBtn = cancel;

    panel.append(title, body, actions);
    this.el.appendChild(panel);
  }

  /** Affiche la demande de confirmation (événement agent.confirm.requested). */
  show(req: AgentConfirmRequest): void {
    this.current = req;
    const effect = req.effect ?? req.effect_class ?? 'mutating';
    this.previouslyFocused = document.activeElement as HTMLElement | null;
    this.descEl.textContent = `L'agent « ${req.session} » demande l'exécution d'un outil.`;
    this.toolEl.textContent = req.tool;
    this.argsEl.textContent = JSON.stringify(req.args, null, 2);
    this.effectBadge.textContent = effect;
    this.effectBadge.className = 'ds-badge ' + (
      effect === 'read_only' ? 'ds-badge--muted'
        : effect === 'network' ? 'ds-badge--info'
          : effect === 'ui_control' ? 'ds-badge--warning' : 'ds-badge--danger'
    );
    this.el.hidden = false;

    this.keyHandler = (e: KeyboardEvent) => {
      if (e.key === 'Escape') { e.preventDefault(); this.decide(false); }
      if (e.key === 'Tab') this.trapFocus(e);
    };
    document.addEventListener('keydown', this.keyHandler, true);
    window.setTimeout(() => this.cancelBtn.focus(), 0);
  }

  private decide(approved: boolean): void {
    if (!this.current) return;
    const callId = this.current.call_id;
    this.current = null;
    this.el.hidden = true;
    if (this.keyHandler) { document.removeEventListener('keydown', this.keyHandler, true); this.keyHandler = null; }
    this.opts.onDecision(callId, approved);
    this.previouslyFocused?.focus?.();
    this.previouslyFocused = null;
  }

  private trapFocus(e: KeyboardEvent): void {
    const focusables = this.el.querySelectorAll<HTMLElement>('button');
    if (focusables.length === 0) return;
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
  }

  get isOpen(): boolean { return !this.el.hidden; }
}