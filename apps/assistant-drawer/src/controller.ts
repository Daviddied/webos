/**
 * AssistantController — machine à états pure du panneau assistant (aucun DOM).
 *
 * Consomme les événements du protocole `agent.*` (§5.4) exposés par un
 * `AgentBridge` (le shell en production, `MockAgentBridge` en démo/test) et
 * produit un snapshot immuable pour la vue (`AssistantDrawer`).
 *
 * Règles :
 *  - le drawer n'appelle jamais `agent.confirm` : la confirmation est rendue
 *    par le dialogue modal du SHELL (§5.10.1) ; le contrôleur se contente
 *    d'exposer `awaitingConfirm`.
 *  - aucune donnée n'est injectée en HTML : la vue utilise `textContent`.
 */

import { maskKey, type CredentialStore } from "./keys.js";
import type {
  AgentBridge,
  AgentConfig,
  AgentEventTopic,
  AgentRunState,
  AuditEntry,
  EffectClassJson,
  ProviderId,
} from "./types.js";

export type ToolStatus = "pending" | "awaiting_confirm" | "ok" | "error" | "denied";

export type ThreadItem =
  | { kind: "user"; id: string; text: string }
  | { kind: "assistant"; id: string; text: string; streaming: boolean; error?: string }
  | {
      kind: "tool";
      id: string;
      callId: number;
      tool: string;
      args: unknown;
      effect?: EffectClassJson;
      status: ToolStatus;
      open: boolean;
      result?: { ok: boolean; duration_ms: number; bytes: number };
    }
  | { kind: "notice"; id: string; level: "info" | "warn" | "error"; text: string };

export interface PendingConfirm {
  callId: number;
  tool: string;
  args: unknown;
  effect: EffectClassJson;
}

export interface AssistantSnapshot {
  session: string;
  provider: ProviderId;
  model: string;
  baseUrl: string;
  maskedKey: string;
  hasStoredKey: boolean;
  streaming: boolean;
  runState: AgentRunState;
  awaitingConfirm: PendingConfirm | null;
  cancelRequested: boolean;
  thread: ThreadItem[];
  audit: AuditEntry[];
  lastError: string | null;
  lastDone: { reason: string; turns: number } | null;
}

export interface ControllerOptions {
  session?: string;
  provider?: ProviderId;
  model?: string;
  baseUrl?: string;
  keyStore?: CredentialStore;
}

export interface ConfigureInput {
  provider?: ProviderId;
  model?: string;
  baseUrl?: string;
  /** Clé API en clair (transmise à `agent_configure`, jamais stockée sans consentement). */
  apiKey?: string;
  /** Demande d'enregistrement dans le keyStore (exige `consent === true`). */
  rememberKey?: boolean;
  consent?: boolean;
}

export const DEFAULT_SESSION = "main";
export const DEFAULT_OPENAI_BASE_URL = "https://api.openai.com/v1";
export const DEFAULT_OPENAI_MODEL = "gpt-4o-mini";

export class AssistantController {
  private readonly bridge: AgentBridge;
  private readonly keyStore?: CredentialStore;
  private readonly listeners = new Set<(s: AssistantSnapshot) => void>();
  private readonly unsubs: Array<() => void> = [];

  private state: AssistantSnapshot;
  private itemSeq = 0;

  constructor(bridge: AgentBridge, options: ControllerOptions = {}) {
    this.bridge = bridge;
    this.keyStore = options.keyStore;
    const provider = options.provider ?? "mock";
    const storedKey = this.keyStore?.load(provider) ?? null;
    this.state = {
      session: options.session ?? DEFAULT_SESSION,
      provider,
      model: provider === "openai_compat" ? (options.model ?? DEFAULT_OPENAI_MODEL) : "mock",
      baseUrl: options.baseUrl ?? DEFAULT_OPENAI_BASE_URL,
      maskedKey: maskKey(storedKey),
      hasStoredKey: !!storedKey,
      streaming: false,
      runState: "idle",
      awaitingConfirm: null,
      cancelRequested: false,
      thread: [],
      audit: [],
      lastError: null,
      lastDone: null,
    };
    this.subscribe();
  }

  /** Abonnement aux changements d'état (la vue s'en sert pour re-rendre). */
  onChange(cb: (snapshot: AssistantSnapshot) => void): () => void {
    this.listeners.add(cb);
    return () => this.listeners.delete(cb);
  }

  /** Snapshot courant (lecture seule). */
  snapshot(): AssistantSnapshot {
    return this.state;
  }

  /** Désabonne des événements du bridge. */
  dispose(): void {
    for (const u of this.unsubs.splice(0)) {
      try {
        u();
      } catch {
        /* ignore */
      }
    }
    this.listeners.clear();
  }

  private subscribe(): void {
    const topics: string[] = [
      "agent.session.started",
      "agent.step",
      "agent.token",
      "agent.tool.call",
      "agent.tool.result",
      "agent.confirm.requested",
      "agent.audit",
      "agent.done",
      "agent.error",
    ];
    for (const t of topics) {
      const unsub = this.bridge.on(t, (payload: any) => {
        this.handleEvent(t, payload);
      });
      this.unsubs.push(unsub);
    }
  }

  private notify(): void {
    const snap = this.state;
    for (const cb of this.listeners) {
      try {
        cb(snap);
      } catch {
        /* un listener défaillant ne casse pas le contrôleur */
      }
    }
  }

  private nextId(prefix: string): string {
    this.itemSeq += 1;
    return `${prefix}_${this.itemSeq}`;
  }

  private pushNotice(level: "info" | "warn" | "error", text: string): void {
    this.state.thread.push({ kind: "notice", id: this.nextId("n"), level, text });
  }

  private ensureStreamingAssistant(): { kind: "assistant"; id: string; text: string; streaming: boolean } {
    const last = this.state.thread[this.state.thread.length - 1];
    if (last && last.kind === "assistant" && last.streaming) {
      return last;
    }
    const item: ThreadItem = {
      kind: "assistant",
      id: this.nextId("a"),
      text: "",
      streaming: true,
    };
    this.state.thread.push(item);
    return item as Extract<ThreadItem, { kind: "assistant" }>;
  }

  private finalizeStreaming(): void {
    for (const item of this.state.thread) {
      if (item.kind === "assistant") item.streaming = false;
    }
    this.state.streaming = false;
  }

  private toolItem(callId: number): Extract<ThreadItem, { kind: "tool" }> | undefined {
    for (let i = this.state.thread.length - 1; i >= 0; i -= 1) {
      const item = this.state.thread[i];
      if (item.kind === "tool" && item.callId === callId) {
        return item as Extract<ThreadItem, { kind: "tool" }>;
      }
    }
    return undefined;
  }

  /** Envoie un message utilisateur (refusé si un tour est en cours). */
  send(text: string): { sent: boolean; reason?: string } {
    const trimmed = text.trim();
    if (!trimmed) return { sent: false, reason: "empty" };
    if (this.state.runState !== "idle" || this.state.streaming) {
      return { sent: false, reason: "busy" };
    }
    this.state.lastError = null;
    this.state.lastDone = null;
    this.state.cancelRequested = false;
    this.state.awaitingConfirm = null;
    this.state.runState = "thinking";
    this.state.streaming = true;
    this.state.thread.push({ kind: "user", id: this.nextId("u"), text: trimmed });
    this.ensureStreamingAssistant();
    this.notify();
    try {
      this.bridge.send(this.state.session, trimmed);
    } catch (err) {
      this.finalizeStreaming();
      this.state.runState = "idle";
      this.state.lastError = "SEND_FAILED";
      this.pushNotice("error", `Envoi impossible : ${(err as Error).message ?? String(err)}`);
      this.notify();
      return { sent: false, reason: "bridge_error" };
    }
    return { sent: true };
  }

  /** Annule le tour en cours (`agent_cancel`, 0x52). */
  cancel(): void {
    if (this.state.runState === "idle" && !this.state.streaming) return;
    this.state.cancelRequested = true;
    this.notify();
    try {
      this.bridge.cancel(this.state.session);
    } catch (err) {
      this.pushNotice("error", `Annulation impossible : ${(err as Error).message ?? String(err)}`);
      this.notify();
    }
  }

  /** Replie/déplie un bloc d'outil. */
  toggleTool(itemId: string): void {
    for (const item of this.state.thread) {
      if (item.kind === "tool" && item.id === itemId) {
        item.open = !item.open;
        this.notify();
        return;
      }
    }
  }

  /**
   * Configure le provider courant (`agent_configure`, 0x50).
   * La clé API n'est stockée dans le `CredentialStore` que si
   * `rememberKey: true` ET `consent: true` (sinon lève/affiche une erreur).
   */
  configure(input: ConfigureInput): { ok: boolean; error?: string } {
    const provider = input.provider ?? this.state.provider;
    if (provider !== "mock" && provider !== "openai_compat") {
      return { ok: false, error: "provider inconnu" };
    }
    if (input.provider !== undefined) this.state.provider = provider;
    if (input.model !== undefined) this.state.model = input.model.trim();
    if (input.baseUrl !== undefined) this.state.baseUrl = input.baseUrl.trim();
    if (provider === "openai_compat" && !this.state.model) this.state.model = DEFAULT_OPENAI_MODEL;
    if (provider === "mock") this.state.model = "mock";

    let apiKey = input.apiKey;
    if (apiKey === undefined) {
      apiKey = this.keyStore?.load(provider) ?? "";
    }
    if (input.rememberKey) {
      try {
        if (!this.keyStore) throw new Error("aucun stockage de clé disponible");
        this.keyStore.save(provider, apiKey, input.consent === true);
      } catch (err) {
        this.state.lastError = "KEY_CONSENT_REQUIRED";
        this.pushNotice("error", (err as Error).message);
        this.notify();
        return { ok: false, error: (err as Error).message };
      }
    }
    const stored = this.keyStore?.load(provider) ?? null;
    this.state.maskedKey = maskKey(apiKey || stored);
    this.state.hasStoredKey = !!stored;

    const cfg: AgentConfig = {
      session: this.state.session,
      provider,
    };
    if (provider === "openai_compat") {
      cfg.base_url = this.state.baseUrl || DEFAULT_OPENAI_BASE_URL;
      cfg.model = this.state.model || DEFAULT_OPENAI_MODEL;
      if (apiKey) cfg.api_key = apiKey;
    }
    try {
      const res = this.bridge.configure(cfg);
      if (res && typeof res === "object" && "pid" in res && typeof res.pid === "number") {
        // pid informatif seulement — aucune donnée sensible
      }
    } catch (err) {
      this.state.lastError = "CONFIGURE_FAILED";
      this.pushNotice("error", `Configuration refusée : ${(err as Error).message ?? String(err)}`);
      this.notify();
      return { ok: false, error: (err as Error).message };
    }
    this.notify();
    return { ok: true };
  }

  /** Oublie la clé stockée (`localStorage`). */
  forgetKey(): void {
    this.keyStore?.clear(this.state.provider);
    this.state.maskedKey = "";
    this.state.hasStoredKey = false;
    this.notify();
  }

  /** Charge l'audit depuis le bridge s'il l'expose (agent_audit, 0x55). */
  loadAudit(): void {
    if (!this.bridge.getAudit) return;
    const entries = this.bridge.getAudit();
    if (Array.isArray(entries)) {
      this.state.audit = entries.slice(-500);
      this.notify();
    }
  }

  /** Traite un événement du protocole. Public pour les tests de protocole. */
  handleEvent(topic: string, payload: any): void {
    const p = payload ?? {};
    switch (topic) {
      case "agent.session.started": {
        this.state.runState = "idle";
        this.state.lastError = null;
        this.pushNotice(
          "info",
          `Session ${p.session ?? this.state.session} prête (${p.provider ?? this.state.provider} · ${p.model ?? this.state.model})`,
        );
        break;
      }
      case "agent.step": {
        this.state.runState = "thinking";
        this.state.streaming = true;
        this.state.awaitingConfirm = null;
        this.ensureStreamingAssistant();
        break;
      }
      case "agent.token": {
        const delta = typeof p.delta === "string" ? p.delta : "";
        if (delta) {
          const item = this.ensureStreamingAssistant();
          item.text += delta;
          item.streaming = true;
        }
        this.state.streaming = true;
        if (this.state.runState === "idle") this.state.runState = "thinking";
        break;
      }
      case "agent.tool.call": {
        this.finalizeStreaming();
        const callId = Number(p.call_id);
        const existing = this.toolItem(callId);
        if (existing) {
          existing.tool = String(p.tool ?? existing.tool);
          existing.args = p.args;
        } else {
          this.state.thread.push({
            kind: "tool",
            id: this.nextId("t"),
            callId,
            tool: String(p.tool ?? ""),
            args: p.args,
            status: "pending",
            open: false,
          });
        }
        break;
      }
      case "agent.tool.result": {
        const callId = Number(p.call_id);
        const item = this.toolItem(callId);
        if (item) {
          item.status = p.ok ? "ok" : "error";
          item.result = {
            ok: !!p.ok,
            duration_ms: Number(p.duration_ms ?? 0),
            bytes: Number(p.bytes ?? 0),
          };
        }
        if (this.state.awaitingConfirm && this.state.awaitingConfirm.callId === callId) {
          this.state.awaitingConfirm = null;
        }
        break;
      }
      case "agent.confirm.requested": {
        this.finalizeStreaming();
        const callId = Number(p.call_id);
        const effect = (p.effect ?? "mutating") as EffectClassJson;
        const item = this.toolItem(callId);
        if (item) {
          item.status = "awaiting_confirm";
          item.effect = effect;
        }
        this.state.awaitingConfirm = {
          callId,
          tool: String(p.tool ?? ""),
          args: p.args,
          effect,
        };
        this.state.runState = "awaiting_confirm";
        break;
      }
      case "agent.audit": {
        const entry = p as AuditEntry;
        if (entry && typeof entry.seq === "number" && !this.state.audit.some((e) => e.seq === entry.seq)) {
          this.state.audit.push(entry);
          this.state.audit.sort((a, b) => a.seq - b.seq);
          if (this.state.audit.length > 500) {
            this.state.audit = this.state.audit.slice(-500);
          }
        }
        break;
      }
      case "agent.done": {
        this.state.lastDone = { reason: String(p.reason ?? "final"), turns: Number(p.turns ?? 0) };
        this.finalizeStreaming();
        this.state.runState = "idle";
        this.state.awaitingConfirm = null;
        this.state.cancelRequested = false;
        if (this.state.lastDone.reason === "cancelled") {
          this.pushNotice("info", "Tour annulé.");
        } else if (this.state.lastDone.reason !== "final") {
          this.pushNotice(
            "warn",
            `Tour terminé : ${this.state.lastDone.reason} (${this.state.lastDone.turns} tours)`,
          );
        }
        break;
      }
      case "agent.error": {
        this.state.lastError = String(p.code ?? "AGENT_ERROR");
        this.pushNotice("error", `[${this.state.lastError}] ${String(p.message ?? "")}`);
        break;
      }
      default:
        break;
    }
    this.notify();
  }
}

/** Libellé d'état pour l'indicateur du drawer. */
export function stateLabel(state: AgentRunState, cancelRequested: boolean): string {
  if (cancelRequested) return "annulation…";
  switch (state) {
    case "idle":
      return "prêt";
    case "thinking":
      return "réflexion…";
    case "tool_pending":
      return "outil en préparation…";
    case "awaiting_confirm":
      return "confirmation requise";
    case "running_tool":
      return "exécution de l'outil…";
    default:
      return state;
  }
}

export type { AgentEventTopic };
