/**
 * Contrat shell §5.10.1 — copie conforme d'ARCHITECTURE.md (propriété t_63780a2f).
 * Toute évolution passe par PR §5 + §13 (additif) ou ADR §10 + ABI_VERSION=2
 * (breaking). Consommateurs : t_0418cf73 (drawer agent), t_2de3e85b (démo).
 *
 * Extension additive locale (signalée sur t_793e468b, commentaire en cours) :
 * `AppContext.ui.open(appId, args?)` — demandé par la carte (« explorateur :
 * ouverture/édition ») : sans lui, une app ne peut pas lancer une autre app,
 * les apps n'ayant pas accès au bus (règle d'or §5.10).
 */
import type { DirEntry, FsChanged, Stat, TermResult } from './abi';

/** Identifiants d'app du registre figé (§5.10.1). */
export type AppId = 'terminal' | 'files' | 'editor' | 'calc' | 'settings' | 'assistant';

/** Classe d'effet JSON d'un outil agent (§5.8). */
export type EffectClassJson = 'read_only' | 'mutating' | 'network' | 'ui_control';

/** Limites d'un run agent (§5.8). */
export interface AgentLimits {
  max_turns?: number;
  max_tokens?: number;
  max_tool_calls?: number;
}

/** Configuration d'un run agent (§5.8, syscall 0x50). */
export interface AgentConfig {
  session: string;
  provider: 'mock' | 'openai_compat';
  /** requis si openai_compat */
  base_url?: string;
  /** requis si openai_compat */
  model?: string;
  /** jamais persisté ; lu depuis localStorage `webos.llm_key.<provider>` */
  api_key?: string;
  auto_approve?: EffectClassJson[];
  limits?: AgentLimits;
}

/** État d'un run agent (§5.8). */
export type AgentRunState =
  | 'idle' | 'thinking' | 'tool_pending' | 'awaiting_confirm' | 'running_tool';

/** État complet visible par le drawer (§5.8, syscall 0x52). */
export interface AgentState {
  session: string;
  state: AgentRunState;
  steps: number;
  tokens_in: number;
  tokens_out: number;
  last_error?: string;
}

/** Topics d'événements agent (§5.8) — jeu clos. */
export type AgentEventTopic =
  | 'agent.session.started' | 'agent.step' | 'agent.token' | 'agent.tool.call'
  | 'agent.tool.result' | 'agent.confirm.requested' | 'agent.audit'
  | 'agent.done' | 'agent.error';

/** Charge d'un tool call demandant confirmation (F-16). */
export interface AgentConfirmRequest {
  session: string;
  call_id: number;
  tool: string;
  args: Record<string, unknown>;
  effect_class: EffectClassJson;
  /** Alias émis par `agent-runtime` (payload bus §5.8) — même valeur. */
  effect?: EffectClassJson;
}

/** Entrée du journal d'audit (§8.4, syscall 0x55). */
export interface AgentAuditEntry {
  seq: number;
  ts_ms: number;
  session: string;
  turn: number;
  tool: string;
  args_digest: string;
  effect: EffectClassJson;
  decision: 'auto' | 'confirmed' | 'denied' | 'timeout' | 'error';
  ok: boolean;
  duration_ms: number;
  error: string | null;
  summary: Record<string, unknown>;
}

/** Résultat d'une syscall agent générique (0x51/0x53/0x54). */
export interface AgentAck {
  ok: boolean;
  session: string;
}

/**
 * Contexte injecté dans chaque app au mount (§5.10.1).
 * `mount(root, ctx)` retourne `unmount()` — obligatoirement idempotent.
 */
export interface AppContext {
  appId: AppId;
  /** Identifiant de fenêtre `w_<n>`, unique, réattribué après fermeture. */
  windowId: string;
  /** Arguments d'ouverture (ex. `editor { path }`). */
  args: Record<string, unknown>;
  /** Accès VFS via syscalls 0x20–0x29 (caps du shell = hôte : toutes). */
  fs: {
    readText(path: string): Promise<string>;
    readBytes(path: string): Promise<Uint8Array>;
    writeText(path: string, content: string): Promise<void>;
    list(path: string): Promise<DirEntry[]>;
    stat(path: string): Promise<Stat>;
    mkdir(path: string, recursive?: boolean): Promise<void>;
    rm(path: string, recursive?: boolean): Promise<void>;
    /** Abonnement `fs_watch` (0x29) ; retourne le désabonnement. */
    watch(prefix: string, cb: (ev: FsChanged) => void): () => void;
  };
  /** Interpréteur CLI du noyau (0x60, synchrone). Commandes : help, ls, cd, pwd, cat, echo, mkdir, touch, rm, ps, kill, uptime, df, tree. */
  term: {
    exec(line: string, cwd: string): TermResult;
  };
  /** Pilotage agent (0x50–0x54). `confirm` réservé au dialogue modal du shell. */
  agent: {
    configure(cfg: AgentConfig): { pid: number };
    send(session: string, text: string): AgentAck;
    cancel(session: string): AgentAck;
    confirm(callId: number, approved: boolean): AgentAck;
    state(session: string): AgentState;
    on(topic: AgentEventTopic, cb: (payload: unknown) => void): () => void;
    /** Entrées du journal d'audit (0x55, lecture seule). */
    audit?(limit?: number): AgentAuditEntry[];
  };
  /** Contrôles UI (bus `ui.*`, caps `ui.control`). */
  ui: {
    /** Publie `ui.notify` sur le bus (§5.10.1 : jamais de raccourci interne). */
    notify(n: { level: 'info' | 'warn' | 'error'; title: string; body?: string; source?: string }): void;
    setTitle(title: string): void;
    close(): void;
    /** Extension additive (signalée t_793e468b) : ouvre/focalise une app. */
    open(appId: AppId, args?: Record<string, unknown>): void;
  };
  /** Tokens du thème courant (instantané CSS custom properties). */
  theme: {
    tokens: Record<string, string>;
    mode: 'dark' | 'light';
  };
}

/** Définition d'app du registre (§5.10.1). */
export interface AppDefinition {
  id: AppId;
  title: string;
  /** Nom d'icône du registre `chrome/icons.ts`. */
  icon: string;
  /** true = une seule fenêtre (reclic = focaliser) ; editor/files/terminal multi-fenêtres possible. */
  singleton: boolean;
  /** `assistant` est un drawer (§5.10.1), pas une fenêtre. */
  presentation: 'window' | 'drawer';
  defaultSize: { w: number; h: number };
  minSize: { w: number; h: number };
  mount(root: HTMLElement, ctx: AppContext): () => void;
}