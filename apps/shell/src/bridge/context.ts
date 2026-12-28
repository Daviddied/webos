/**
 * Fabrique d'AppContext (§5.10.1) — le seul endroit où les syscalls sont
 * wrappés pour les apps. Règle d'or : une app ne parle jamais au WASM
 * directement, ne connaît pas l'ABI L0, ne stocke rien en localStorage.
 *
 * `ui.open` est une extension additive (signalée t_793e468b) : sans elle,
 * une app ne peut pas lancer une autre app (ni les apps ni le bus n'y
 * donnent accès directement — cf. explorateur → éditeur).
 */
import type {
  AgentAck, AgentConfig, AgentEventTopic, AppContext, AppId,
} from './contract';
import type { DirEntry, FsChanged, Stat, TermResult } from './abi';
import type { KernelHost } from './kernel-host';
import type { ThemeManager } from '../chrome/theme';
import type { NotificationCenter } from '../chrome/notifications';
import type { WindowManager } from '../wm/wm';
import {
  SC_AGENT_AUDIT, SC_AGENT_CANCEL, SC_AGENT_CONFIRM, SC_AGENT_SEND, SC_AGENT_STATE,
  SC_FS_LIST, SC_FS_MKDIR, SC_FS_RM, SC_FS_STAT,
  SC_AGENT_CONFIGURE,
} from './syscalls';
import { SyscallError } from './syscalls';

export interface ContextDeps {
  host: KernelHost;
  wm: WindowManager;
  theme: ThemeManager;
  notifications: NotificationCenter;
}

/** Construit le contexte injecté au mount d'une app. */
export function makeContext(deps: ContextDeps, appId: AppId, windowId: string, args: Record<string, unknown>): AppContext {
  const { host, wm, theme } = deps;

  const unwrap = <T>(r: { ok: true; data: T } | { ok: false; err: { code: number; name: string; message: string } }): T => {
    if (r.ok) return r.data;
    throw new SyscallError(r.err);
  };

  const ctx: AppContext = {
    appId,
    windowId,
    args,

    fs: {
      readText(path: string): Promise<string> {
        return host.readTextFile(path);
      },
      readBytes(path: string): Promise<Uint8Array> {
        return host.readFileBytes(path);
      },
      writeText(path: string, content: string): Promise<void> {
        return host.writeTextFile(path, content);
      },
      list(path: string): Promise<DirEntry[]> {
        const data = unwrap(host.syscall(SC_FS_LIST, { path }));
        return Promise.resolve((data as { entries: DirEntry[] }).entries ?? []);
      },
      stat(path: string): Promise<Stat> {
        return Promise.resolve(unwrap(host.syscall(SC_FS_STAT, { path })) as Stat);
      },
      mkdir(path: string, recursive = false): Promise<void> {
        unwrap(host.syscall(SC_FS_MKDIR, { path, recursive }));
        return Promise.resolve();
      },
      rm(path: string, recursive = false): Promise<void> {
        unwrap(host.syscall(SC_FS_RM, { path, recursive }));
        return Promise.resolve();
      },
      watch(prefix: string, cb: (ev: FsChanged) => void): () => void {
        // Filtrage client-side sur le broadcast fs.changed (voir kernel-host.ts :
        // fs_watch créerait des copies en double côté hôte).
        return host.on('fs.changed', (_topic, payload) => {
          const ev = payload as FsChanged;
          if (!ev || typeof ev.path !== 'string') return;
          if (ev.path === prefix || ev.path.startsWith(prefix.endsWith('/') ? prefix : `${prefix}/`)) {
            cb(ev);
          }
        });
      },
    },

    term: {
      exec(line: string, cwd: string): TermResult {
        const r = host.termExec(line, cwd);
        if (!r.ok) {
          return { stdout: '', stderr: `erreur: ${r.err.name}: ${r.err.message}`, exit_code: 1, cwd };
        }
        return r.data as TermResult;
      },
    },

    agent: {
      configure(cfg: AgentConfig): { pid: number } {
        const data = unwrap(host.syscall(SC_AGENT_CONFIGURE, cfg as unknown as Record<string, unknown>));
        return data as { pid: number };
      },
      send(session: string, text: string): AgentAck {
        const data = unwrap(host.syscall(SC_AGENT_SEND, { session, text }));
        return data as AgentAck;
      },
      cancel(session: string): AgentAck {
        const data = unwrap(host.syscall(SC_AGENT_CANCEL, { session }));
        return data as AgentAck;
      },
      confirm(callId: number, approved: boolean): AgentAck {
        // Normalement réservé au dialogue shell (F-16) — exposé ici pour
        // conformité du contrat §5.10.1 ; le dialogue l'appelle via host.
        const data = unwrap(host.syscall(SC_AGENT_CONFIRM, { call_id: callId, approved }));
        return data as AgentAck;
      },
      state(session: string) {
        const data = unwrap(host.syscall(SC_AGENT_STATE, { session }));
        return data as import('./contract').AgentState;
      },
      on(topic: AgentEventTopic, cb: (payload: unknown) => void): () => void {
        return host.on(topic, (_t, payload) => cb(payload));
      },
      audit(limit = 500) {
        const data = unwrap(host.syscall(SC_AGENT_AUDIT, { limit })) as {
          entries?: import('./contract').AgentAuditEntry[];
        };
        return data.entries ?? [];
      },
    },

    ui: {
      notify(n): void {
        // Chemin unique : publication bus `ui.notify` → le centre de
        // notifications la reçoit par souscription `ui.>` (câblage main.ts).
        // Pas de push direct : éviter les doublons (latence bus ≤ 1 frame).
        host.publish('ui.notify', n as unknown as Record<string, unknown>);
      },
      setTitle(title: string): void {
        const w = wm.get(windowId);
        w?.view.setTitle(title);
      },
      close(): void {
        wm.close(windowId);
      },
      open(appId: AppId, appArgs: Record<string, unknown> = {}): void {
        wm.open(appId, appArgs);
      },
    },

    theme: {
      tokens: theme.tokens(),
      mode: theme.resolved,
    },
  };

  // Bus ui.open_app : une app peut demander l'ouverture d'une autre (payload §5.4).
  // (Le shell écoute déjà ui.> ; ici on ne fait que publier.)

  return ctx;
}