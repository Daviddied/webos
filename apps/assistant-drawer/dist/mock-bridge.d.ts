/**
 * MockAgentBridge — simulation locale du protocole `agent.*` (§5.4) sans noyau
 * ni réseau. Sert la démo du drawer (`demo.html`) et les tests UI.
 *
 * Script déterministe identique au provider `mock` du runtime (§5.9) :
 * « crée un fichier notes.md avec un plan de projet » → `agent.tool.call
 * fs.write` → `agent.confirm.requested` → (confirmation) → `agent.tool.result`
 * + `agent.audit` + réponse finale. La clé API n'est jamais utilisée ici.
 */
import type { AgentBridge, AgentConfig, AgentState, AuditEntry } from "./types.js";
export interface MockBridgeOptions {
    /** Latence entre étapes en ms (0 = synchrone, tests déterministes). */
    latencyMs?: number;
}
export declare class MockAgentBridge implements AgentBridge {
    private readonly listeners;
    private readonly latencyMs;
    private cfg;
    private st;
    private auditEntries;
    private seq;
    private callSeq;
    private timers;
    private pendingConfirm;
    private nowMs;
    constructor(options?: MockBridgeOptions);
    on(topic: string, cb: (payload: any) => void): () => void;
    private emit;
    /** Exécute une suite d'étapes, synchronement (latence 0) ou décalées. */
    private run;
    private clearTimers;
    private pushAudit;
    configure(cfg: AgentConfig): {
        pid: number;
    };
    send(session: string, text: string): void;
    confirm(callId: number, approved: boolean): void;
    cancel(session: string): void;
    state(_session: string): AgentState;
    getAudit(): AuditEntry[];
    dispose(): void;
}
