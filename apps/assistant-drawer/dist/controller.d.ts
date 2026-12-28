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
import { type CredentialStore } from "./keys.js";
import type { AgentBridge, AgentEventTopic, AgentRunState, AuditEntry, EffectClassJson, ProviderId } from "./types.js";
export type ToolStatus = "pending" | "awaiting_confirm" | "ok" | "error" | "denied";
export type ThreadItem = {
    kind: "user";
    id: string;
    text: string;
} | {
    kind: "assistant";
    id: string;
    text: string;
    streaming: boolean;
    error?: string;
} | {
    kind: "tool";
    id: string;
    callId: number;
    tool: string;
    args: unknown;
    effect?: EffectClassJson;
    status: ToolStatus;
    open: boolean;
    result?: {
        ok: boolean;
        duration_ms: number;
        bytes: number;
    };
} | {
    kind: "notice";
    id: string;
    level: "info" | "warn" | "error";
    text: string;
};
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
    lastDone: {
        reason: string;
        turns: number;
    } | null;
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
export declare const DEFAULT_SESSION = "main";
export declare const DEFAULT_OPENAI_BASE_URL = "https://api.openai.com/v1";
export declare const DEFAULT_OPENAI_MODEL = "gpt-4o-mini";
export declare class AssistantController {
    private readonly bridge;
    private readonly keyStore?;
    private readonly listeners;
    private readonly unsubs;
    private state;
    private itemSeq;
    constructor(bridge: AgentBridge, options?: ControllerOptions);
    /** Abonnement aux changements d'état (la vue s'en sert pour re-rendre). */
    onChange(cb: (snapshot: AssistantSnapshot) => void): () => void;
    /** Snapshot courant (lecture seule). */
    snapshot(): AssistantSnapshot;
    /** Désabonne des événements du bridge. */
    dispose(): void;
    private subscribe;
    private notify;
    private nextId;
    private pushNotice;
    private ensureStreamingAssistant;
    private finalizeStreaming;
    private toolItem;
    /** Envoie un message utilisateur (refusé si un tour est en cours). */
    send(text: string): {
        sent: boolean;
        reason?: string;
    };
    /** Annule le tour en cours (`agent_cancel`, 0x52). */
    cancel(): void;
    /** Replie/déplie un bloc d'outil. */
    toggleTool(itemId: string): void;
    /**
     * Configure le provider courant (`agent_configure`, 0x50).
     * La clé API n'est stockée dans le `CredentialStore` que si
     * `rememberKey: true` ET `consent: true` (sinon lève/affiche une erreur).
     */
    configure(input: ConfigureInput): {
        ok: boolean;
        error?: string;
    };
    /** Oublie la clé stockée (`localStorage`). */
    forgetKey(): void;
    /** Charge l'audit depuis le bridge s'il l'expose (agent_audit, 0x55). */
    loadAudit(): void;
    /** Traite un événement du protocole. Public pour les tests de protocole. */
    handleEvent(topic: string, payload: any): void;
}
/** Libellé d'état pour l'indicateur du drawer. */
export declare function stateLabel(state: AgentRunState, cancelRequested: boolean): string;
export type { AgentEventTopic };
