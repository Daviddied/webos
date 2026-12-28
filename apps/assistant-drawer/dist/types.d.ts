/**
 * Types du contrat shell/agent (§5.10.1) — miroir exact des payloads JSON §5.4 / §5.6.
 * Copie contractuelle : ne pas diverger de ARCHITECTURE.md §5.10.1.
 */
export type AppId = "terminal" | "files" | "editor" | "calc" | "settings" | "assistant";
export type EffectClassJson = "read_only" | "mutating" | "network" | "ui_control";
export type AgentRunState = "idle" | "thinking" | "tool_pending" | "awaiting_confirm" | "running_tool";
export type ProviderId = "mock" | "openai_compat";
export interface AgentLimits {
    max_turns: number;
    max_tool_calls: number;
    max_context_tokens: number;
    max_output_tokens: number;
    timeout_llm_ms: number;
    timeout_tool_ms: number;
    max_consecutive_errors: number;
}
export interface AgentConfig {
    session: string;
    provider: ProviderId;
    base_url?: string;
    model?: string;
    api_key?: string;
    auto_approve?: EffectClassJson[];
    limits?: Partial<AgentLimits>;
}
export interface AgentState {
    state: AgentRunState;
    turn: number;
    pending?: {
        call_id: number;
        tool: string;
        args: unknown;
        effect: EffectClassJson;
    };
}
export interface AgentEventTopic {
    "agent.session.started": {
        session: string;
        provider: string;
        model: string;
    };
    "agent.step": {
        session: string;
        turn: number;
    };
    "agent.token": {
        session: string;
        delta: string;
    };
    "agent.tool.call": {
        session: string;
        call_id: number;
        tool: string;
        args: unknown;
    };
    "agent.tool.result": {
        session: string;
        call_id: number;
        tool: string;
        ok: boolean;
        duration_ms: number;
        bytes: number;
    };
    "agent.confirm.requested": {
        session: string;
        call_id: number;
        tool: string;
        args: unknown;
        effect: EffectClassJson;
    };
    "agent.audit": AuditEntry;
    "agent.done": {
        session: string;
        reason: "final" | "max_turns" | "cancelled" | "error";
        turns: number;
    };
    "agent.error": {
        session: string;
        code: string;
        message: string;
    };
}
export type AgentEventTopicName = keyof AgentEventTopic;
export interface AuditEntry {
    seq: number;
    ts_ms: number;
    session: string;
    turn: number;
    tool: string;
    args_digest: string;
    effect: EffectClassJson;
    decision: "auto" | "confirmed" | "denied" | "timeout" | "error";
    ok: boolean;
    duration_ms: number;
    error: string | null;
    summary: Record<string, unknown>;
}
/** Sous-ensemble d'`AppContext` (§5.10.1) consommé par le drawer. */
export interface AssistantAgentContext {
    configure(cfg: AgentConfig): {
        pid: number;
    } | void;
    send(session: string, text: string): void;
    cancel(session: string): void;
    confirm(callId: number, approved: boolean): void;
    state(session: string): AgentState;
    on<K extends AgentEventTopicName>(topic: K | "agent.>", cb: (payload: AgentEventTopic[K] | unknown) => void): () => void;
}
export interface AssistantAppContext {
    appId?: AppId;
    agent: AssistantAgentContext;
    ui?: {
        notify?(n: {
            level: "info" | "warn" | "error";
            title: string;
            body?: string;
        }): void;
        close?(): void;
        setTitle?(t: string): void;
    };
}
/** Bridge minimal attendu par le contrôleur (tests, mock et shell). */
export interface AgentBridge {
    configure(cfg: AgentConfig): {
        pid?: number;
    } | void;
    send(session: string, text: string): void;
    cancel(session: string): void;
    confirm(callId: number, approved: boolean): void;
    state(session: string): AgentState;
    on(topic: string, cb: (payload: any) => void): () => void;
    getAudit?(): AuditEntry[];
}
