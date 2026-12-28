/**
 * MockAgentBridge — simulation locale du protocole `agent.*` (§5.4) sans noyau
 * ni réseau. Sert la démo du drawer (`demo.html`) et les tests UI.
 *
 * Script déterministe identique au provider `mock` du runtime (§5.9) :
 * « crée un fichier notes.md avec un plan de projet » → `agent.tool.call
 * fs.write` → `agent.confirm.requested` → (confirmation) → `agent.tool.result`
 * + `agent.audit` + réponse finale. La clé API n'est jamais utilisée ici.
 */

import type {
  AgentBridge,
  AgentConfig,
  AgentState,
  AuditEntry,
  EffectClassJson,
} from "./types.js";

export interface MockBridgeOptions {
  /** Latence entre étapes en ms (0 = synchrone, tests déterministes). */
  latencyMs?: number;
}

function findMdFilename(text: string): string | null {
  const matches = text.match(/[A-Za-z0-9_./-]+\.md/g);
  return matches && matches.length > 0 ? matches[0] : null;
}

function extractDetail(userText: string): string {
  const lower = userText.toLowerCase();
  for (const marker of [" avec ", " contenant ", " with "]) {
    const pos = lower.indexOf(marker);
    if (pos >= 0) {
      const detail = userText.slice(pos + marker.length).trim();
      if (detail) return detail;
    }
  }
  return userText.trim();
}

export class MockAgentBridge implements AgentBridge {
  private readonly listeners = new Map<string, Set<(p: any) => void>>();
  private readonly latencyMs: number;
  private cfg: AgentConfig = { session: "main", provider: "mock" };
  private st: AgentState = { state: "idle", turn: 0 };
  private auditEntries: AuditEntry[] = [];
  private seq = 0;
  private callSeq = 0;
  private timers: Array<ReturnType<typeof setTimeout>> = [];
  private pendingConfirm: { callId: number; tool: string; args: any; effect: EffectClassJson } | null = null;
  private nowMs = 1_790_000_000_000;

  constructor(options: MockBridgeOptions = {}) {
    this.latencyMs = options.latencyMs ?? 0;
  }

  on(topic: string, cb: (payload: any) => void): () => void {
    let set = this.listeners.get(topic);
    if (!set) {
      set = new Set();
      this.listeners.set(topic, set);
    }
    set.add(cb);
    return () => {
      set?.delete(cb);
    };
  }

  private emit(topic: string, payload: unknown): void {
    const set = this.listeners.get(topic);
    if (!set) return;
    // copie : un handler qui s'abonne/désabonne pendant l'émission ne perturbe pas
    for (const cb of [...set]) {
      cb(JSON.parse(JSON.stringify(payload)));
    }
  }

  /** Exécute une suite d'étapes, synchronement (latence 0) ou décalées. */
  private run(steps: Array<() => void>): void {
    this.clearTimers();
    if (this.latencyMs <= 0) {
      for (const step of steps) step();
      return;
    }
    let delay = this.latencyMs;
    for (const step of steps) {
      const t = setTimeout(() => {
        step();
      }, delay);
      this.timers.push(t);
      delay += this.latencyMs;
    }
  }

  private clearTimers(): void {
    for (const t of this.timers.splice(0)) clearTimeout(t);
  }

  private pushAudit(entry: Omit<AuditEntry, "seq" | "ts_ms">): AuditEntry {
    this.seq += 1;
    this.nowMs += 16;
    const full: AuditEntry = { seq: this.seq, ts_ms: this.nowMs, ...entry };
    this.auditEntries.push(full);
    return full;
  }

  configure(cfg: AgentConfig): { pid: number } {
    this.cfg = cfg;
    this.pendingConfirm = null;
    this.st = { state: "idle", turn: 0 };
    const model = cfg.provider === "mock" ? "mock" : (cfg.model ?? "gpt-4o-mini");
    this.emit("agent.session.started", { session: cfg.session, provider: cfg.provider, model });
    return { pid: 4 };
  }

  send(session: string, text: string): void {
    if (this.st.state !== "idle") {
      throw new Error("un tour est déjà en cours (EAGAIN)");
    }
    this.st = { state: "thinking", turn: 1 };
    const name = findMdFilename(text);
    const wantsCreate = /cr[ée]e|cr[ée]er|cree|creer/i.test(text);
    const steps: Array<() => void> = [];
    steps.push(() => this.emit("agent.step", { session, turn: 1 }));

    if (name && wantsCreate) {
      const path = name.startsWith("/") ? name : `/home/user/${name.replace(/^\.\//, "")}`;
      const detail = extractDetail(text);
      const content = `# ${name}\n\n${detail}\n`;
      const args = { path, content, mode: "overwrite" };
      this.callSeq += 1;
      const callId = this.callSeq;
      steps.push(() => this.emit("agent.token", { session, delta: "Je vais créer le fichier " }));
      steps.push(() => this.emit("agent.token", { session, delta: `${path}.` }));
      steps.push(() => {
        this.st = { state: "tool_pending", turn: 1 };
        this.emit("agent.tool.call", { session, call_id: callId, tool: "fs.write", args });
      });
      steps.push(() => {
        this.pendingConfirm = { callId, tool: "fs.write", args, effect: "mutating" };
        this.st = {
          state: "awaiting_confirm",
          turn: 1,
          pending: { call_id: callId, tool: "fs.write", args, effect: "mutating" },
        };
        this.emit("agent.confirm.requested", {
          session,
          call_id: callId,
          tool: "fs.write",
          args,
          effect: "mutating",
        });
      });
    } else {
      steps.push(() =>
        this.emit("agent.token", {
          session,
          delta:
            "Mode mock — aucun outil déclenché. Essayez : « crée un fichier notes.md avec un plan de projet ».",
        }),
      );
      steps.push(() => {
        this.st = { state: "idle", turn: 0 };
        this.emit("agent.done", { session, reason: "final", turns: 1 });
      });
    }
    this.run(steps);
  }

  confirm(callId: number, approved: boolean): void {
    const pc = this.pendingConfirm;
    if (!pc || pc.callId !== callId) {
      throw new Error("appel inconnu ou expiré (ENOENT)");
    }
    this.pendingConfirm = null;
    const session = this.cfg.session;
    const path = String(pc.args?.path ?? "");
    const bytes = approved ? String(pc.args?.content ?? "").length : 0;
    this.st = { state: "running_tool", turn: 1 };
    const steps: Array<() => void> = [];
    steps.push(() => {
      this.emit("agent.tool.result", {
        session,
        call_id: callId,
        tool: pc.tool,
        ok: approved,
        duration_ms: 2,
        bytes,
      });
    });
    steps.push(() => {
      const entry = this.pushAudit({
        session,
        turn: 1,
        tool: pc.tool,
        args_digest: `sha256:${"0".repeat(56)}${callId.toString(16).padStart(8, "0")}`,
        effect: pc.effect,
        decision: approved ? "confirmed" : "denied",
        ok: approved,
        duration_ms: approved ? 2 : 0,
        error: approved ? null : "TOOL_DENIED",
        summary: { path, bytes },
      });
      this.emit("agent.audit", entry);
    });
    steps.push(() => {
      this.st = { state: "thinking", turn: 2 };
      this.emit("agent.step", { session, turn: 2 });
    });
    steps.push(() =>
      this.emit("agent.token", {
        session,
        delta: approved
          ? `C'est fait — fs.write : ${path} (${bytes} octets).`
          : `Action refusée (TOOL_DENIED) : ${path} n'a pas été créé.`,
      }),
    );
    steps.push(() => {
      this.st = { state: "idle", turn: 0 };
      this.emit("agent.done", { session, reason: "final", turns: 2 });
    });
    this.run(steps);
  }

  cancel(session: string): void {
    if (this.st.state === "idle") return;
    this.clearTimers();
    this.pendingConfirm = null;
    const turns = this.st.turn;
    this.st = { state: "idle", turn: 0 };
    this.emit("agent.done", { session, reason: "cancelled", turns });
  }

  state(_session: string): AgentState {
    return JSON.parse(JSON.stringify(this.st)) as AgentState;
  }

  getAudit(): AuditEntry[] {
    return JSON.parse(JSON.stringify(this.auditEntries)) as AuditEntry[];
  }

  dispose(): void {
    this.clearTimers();
    this.listeners.clear();
  }
}
