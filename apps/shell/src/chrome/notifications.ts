/**
 * Centre de notifications (§3.5 SPEC-COMPONENTS) : panneau
 * `.ds-notification-center` + entrées `.ds-notification` (base.css), pile de
 * toasts `.ds-toast` (empilées via `.ds-toasts`, shell.css). Alimenté par le
 * topic bus `ui.notify`. Badge non-lus relayé à la menubar.
 *
 * Sécurité UI (§5.10.1) : titre/corps rendus via `textContent` uniquement.
 */
import { iconEl } from './icons';

export interface NotificationPayload {
  level: 'info' | 'warn' | 'error';
  title: string;
  body?: string;
  source?: string;
}

interface HistoryItem extends NotificationPayload {
  ts: number;
  unread: boolean;
}

export interface NotificationsOptions {
  onUnreadChange(n: number): void;
  maxToasts?: number;
}

export class NotificationCenter {
  readonly panel: HTMLElement;
  readonly toastLayer: HTMLElement;
  private opts: NotificationsOptions;
  private history: HistoryItem[] = [];
  private unread = 0;
  private open = false;
  private listEl: HTMLElement;
  private clearBtn: HTMLButtonElement;

  constructor(opts: NotificationsOptions) {
    this.opts = opts;

    // Pile de toasts (conteneur ; chaque toast est empilé en flux).
    this.toastLayer = document.createElement('div');
    this.toastLayer.className = 'ds-toasts';
    this.toastLayer.setAttribute('aria-live', 'polite');
    this.toastLayer.setAttribute('aria-relevant', 'additions');

    // Panneau centre (base.css .ds-notification-center).
    this.panel = document.createElement('aside');
    this.panel.className = 'ds-notification-center';
    this.panel.hidden = true;
    this.panel.setAttribute('role', 'dialog');
    this.panel.setAttribute('aria-label', 'Centre de notifications');

    const header = document.createElement('div');
    header.className = 'ds-notification-center__header';
    const title = document.createElement('h2');
    title.className = 'ds-notification-center__title';
    title.textContent = 'Notifications';
    this.clearBtn = document.createElement('button');
    this.clearBtn.type = 'button';
    this.clearBtn.className = 'ds-btn ds-btn--ghost ds-btn--sm';
    this.clearBtn.textContent = 'Tout effacer';
    this.clearBtn.addEventListener('click', () => this.clearHistory());
    header.append(title, this.clearBtn);

    this.listEl = document.createElement('div');
    this.listEl.className = 'ds-notification-center__list ds-scroll';
    this.listEl.setAttribute('role', 'list');

    const empty = document.createElement('p');
    empty.className = 'ds-notification-center__empty';
    empty.textContent = 'Aucune notification';
    this.listEl.appendChild(empty);

    this.panel.append(header, this.listEl);

    // Échap ferme le panneau.
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && this.open) this.toggle(false);
    });
  }

  /** Publie une notification (toast + historique + badge). */
  push(n: NotificationPayload): void {
    const item: HistoryItem = { ...n, ts: Date.now(), unread: true };
    this.history.unshift(item);
    if (this.history.length > 50) this.history.pop();
    this.unread++;
    this.opts.onUnreadChange(this.unread);
    this.renderToast(item);
    this.renderHistory();
  }

  private renderToast(n: HistoryItem): void {
    const max = this.opts.maxToasts ?? 3;
    while (this.toastLayer.children.length >= max) {
      this.toastLayer.removeChild(this.toastLayer.firstChild!);
    }
    const toast = document.createElement('div');
    toast.className = `ds-toast ds-toast--${n.level}`;
    toast.setAttribute('role', n.level === 'error' ? 'alert' : 'status');

    const ic = document.createElement('span');
    ic.className = 'ds-toast__icon';
    ic.appendChild(iconEl(n.level === 'error' ? 'error' : n.level === 'warn' ? 'warn' : 'info', 16));

    const col = document.createElement('div');
    col.className = 'ds-toast__col';
    const title = document.createElement('div');
    title.className = 'ds-toast__title';
    title.textContent = n.title;
    col.appendChild(title);
    if (n.body) {
      const body = document.createElement('div');
      body.className = 'ds-toast__body';
      body.textContent = n.body;
      col.appendChild(body);
    }

    const close = document.createElement('button');
    close.type = 'button';
    close.className = 'ds-toast__close';
    close.setAttribute('aria-label', 'Fermer la notification');
    close.appendChild(iconEl('x', 12));
    close.addEventListener('click', () => toast.remove());

    toast.append(ic, col, close);
    this.toastLayer.appendChild(toast);

    // Auto-dismiss 6 s (sauf erreur : 10 s).
    const ttl = n.level === 'error' ? 10000 : 6000;
    window.setTimeout(() => {
      toast.classList.add('ds-toast--out');
      window.setTimeout(() => toast.remove(), 250);
    }, ttl);
  }

  private renderHistory(): void {
    this.listEl.replaceChildren();
    if (this.history.length === 0) {
      const empty = document.createElement('p');
      empty.className = 'ds-notification-center__empty';
      empty.textContent = 'Aucune notification';
      this.listEl.appendChild(empty);
      return;
    }
    for (const n of this.history) {
      const row = document.createElement('div');
      row.className = `ds-notification ds-notification--${n.level}` + (n.unread ? ' ds-notification--unread' : '');
      row.setAttribute('role', 'listitem');

      const ic = document.createElement('span');
      ic.className = `ds-notification__icon ds-notification__icon--${n.level}`;
      ic.appendChild(iconEl(n.level === 'error' ? 'error' : n.level === 'warn' ? 'warn' : 'info', 16));

      const col = document.createElement('div');
      col.className = 'ds-notification__col';
      const title = document.createElement('div');
      title.className = 'ds-notification__title';
      title.textContent = n.title;
      col.appendChild(title);
      if (n.body) {
        const body = document.createElement('div');
        body.className = 'ds-notification__body';
        body.textContent = n.body;
        col.appendChild(body);
      }

      const time = document.createElement('span');
      time.className = 'ds-notification__time';
      time.textContent = new Date(n.ts).toLocaleTimeString('fr-FR', { hour: '2-digit', minute: '2-digit' });

      row.append(ic, col, time);
      row.addEventListener('click', () => {
        n.unread = false;
        row.classList.remove('ds-notification--unread');
      });
      this.listEl.appendChild(row);
    }
  }

  toggle(show?: boolean): void {
    this.open = show ?? !this.open;
    this.panel.hidden = !this.open;
    if (this.open) {
      this.unread = 0;
      this.opts.onUnreadChange(0);
      for (const n of this.history) n.unread = false;
      this.renderHistory();
      this.clearBtn.focus();
    }
  }

  get isOpen(): boolean { return this.open; }

  private clearHistory(): void {
    this.history = [];
    this.renderHistory();
  }
}