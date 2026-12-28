/**
 * Menubar (§3.2 SPEC-COMPONENTS) : bouton démarrer, horloge, bouton thème,
 * cloche de notifications (badge). Raccourcis : ⌘Space (démarrer), ⌘/ (drawer
 * — câblé par main.ts).
 */
import { iconEl } from './icons';

export interface MenubarOptions {
  onStartToggle(): void;
  onThemeToggle(): void;
  onNotificationsToggle(): void;
}

export class Menubar {
  readonly el: HTMLElement;
  private clockEl: HTMLElement;
  private themeBtn: HTMLButtonElement;
  private badge: HTMLElement;
  private clockTimer = 0;
  private unread = 0;

  constructor(opts: MenubarOptions) {
    this.el = document.createElement('header');
    this.el.className = 'ds-menubar';
    this.el.setAttribute('role', 'banner');

    // -- Bouton démarrer --
    const startBtn = document.createElement('button');
    startBtn.type = 'button';
    startBtn.className = 'ds-menubar__start';
    startBtn.setAttribute('aria-label', 'Menu démarrer (Ctrl+Espace)');
    startBtn.appendChild(iconEl('start', 18));
    const startText = document.createElement('span');
    startText.textContent = 'Démarrer';
    startBtn.appendChild(startText);
    startBtn.addEventListener('click', opts.onStartToggle);

    // -- Centre : titre du système --
    const center = document.createElement('div');
    center.className = 'ds-menubar__center';
    const sysName = document.createElement('span');
    sysName.className = 'ds-menubar__sysname';
    sysName.textContent = 'WebOS';
    center.appendChild(sysName);

    // -- Droite : thème, notifications, horloge --
    const right = document.createElement('div');
    right.className = 'ds-menubar__right';

    this.themeBtn = document.createElement('button');
    this.themeBtn.type = 'button';
    this.themeBtn.className = 'ds-menubar__iconbtn';
    this.themeBtn.setAttribute('aria-label', 'Basculer le thème');
    this.themeBtn.appendChild(iconEl('moon', 16));
    this.themeBtn.addEventListener('click', opts.onThemeToggle);

    const bellBtn = document.createElement('button');
    bellBtn.type = 'button';
    bellBtn.className = 'ds-menubar__iconbtn ds-menubar__bell';
    bellBtn.setAttribute('aria-label', 'Notifications');
    bellBtn.appendChild(iconEl('bell', 16));
    this.badge = document.createElement('span');
    this.badge.className = 'ds-menubar__badge';
    this.badge.hidden = true;
    bellBtn.appendChild(this.badge);
    bellBtn.addEventListener('click', opts.onNotificationsToggle);

    this.clockEl = document.createElement('time');
    this.clockEl.className = 'ds-menubar__clock';
    this.clockEl.setAttribute('datetime', new Date().toISOString());

    right.append(this.themeBtn, bellBtn, this.clockEl);
    this.el.append(startBtn, center, right);

    this.tickClock();
    this.clockTimer = window.setInterval(() => this.tickClock(), 1000);
  }

  private tickClock(): void {
    const now = new Date();
    const hh = String(now.getHours()).padStart(2, '0');
    const mm = String(now.getMinutes()).padStart(2, '0');
    this.clockEl.textContent = `${hh}:${mm}`;
    this.clockEl.setAttribute('datetime', now.toISOString());
    this.clockEl.setAttribute('aria-label', `Horloge : ${hh}:${mm}`);
  }

  /** Met à jour l'icône du bouton thème selon le thème résolu. */
  setThemeIcon(resolved: 'dark' | 'light'): void {
    this.themeBtn.replaceChildren(iconEl(resolved === 'dark' ? 'moon' : 'sun', 16));
    this.themeBtn.setAttribute('aria-label',
      resolved === 'dark' ? 'Thème sombre — basculer vers clair' : 'Thème clair — basculer vers sombre');
  }

  /** Badge de notifications non lues. */
  setUnread(n: number): void {
    this.unread = n;
    this.badge.hidden = n === 0;
    this.badge.textContent = n > 9 ? '9+' : String(n);
    const bell = this.el.querySelector('.ds-menubar__bell');
    bell?.setAttribute('aria-label', n === 0 ? 'Notifications' : `Notifications (${n} non lues)`);
  }

  get unreadCount(): number { return this.unread; }

  dispose(): void {
    if (this.clockTimer) clearInterval(this.clockTimer);
  }
}