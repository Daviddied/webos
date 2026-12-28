// Tests du contrôleur (état pur, sans DOM) — node --test.
import test from "node:test";
import assert from "node:assert/strict";

import {
  AssistantController,
  MockAgentBridge,
  createLocalStorageKeyStore,
  API_KEY_WARNING,
  maskKey,
} from "../dist/index.js";
import { createMemoryStorage } from "./mini-dom.mjs";

const PROMPT = "crée un fichier notes.md avec un plan de projet";

class SpyBridge {
  constructor() {
    this.listeners = new Map();
    this.calls = [];
    this.audit = [];
  }
  on(topic, cb) {
    if (!this.listeners.has(topic)) this.listeners.set(topic, new Set());
    this.listeners.get(topic).add(cb);
    return () => this.listeners.get(topic).delete(cb);
  }
  emit(topic, payload) {
    for (const cb of [...(this.listeners.get(topic) ?? [])]) cb(payload);
  }
  configure(cfg) {
    this.calls.push({ op: "configure", cfg });
    return { pid: 4 };
  }
  send(session, text) {
    this.calls.push({ op: "send", session, text });
  }
  cancel(session) {
    this.calls.push({ op: "cancel", session });
  }
  confirm(callId, approved) {
    this.calls.push({ op: "confirm", callId, approved });
  }
  state(session) {
    return { state: "idle", turn: 0 };
  }
  getAudit() {
    return this.audit;
  }
}

test("session.started → notice et provider affiché", () => {
  const bridge = new MockAgentBridge();
  const c = new AssistantController(bridge, { provider: "mock" });
  c.configure({ provider: "mock" });
  const snap = c.snapshot();
  assert.equal(snap.provider, "mock");
  assert.equal(snap.runState, "idle");
  assert.ok(snap.thread.some((i) => i.kind === "notice" && i.text.includes("Session main prête")));
  c.dispose();
});

test("prompt mock → outil repliable, confirmation requise, puis exécution après accord", () => {
  const bridge = new MockAgentBridge();
  const c = new AssistantController(bridge);
  c.configure({ provider: "mock" });

  const r = c.send(PROMPT);
  assert.equal(r.sent, true);
  let snap = c.snapshot();
  // l'utilisateur voit son message, puis l'appel d'outil en attente de confirmation
  assert.equal(snap.thread[0].kind, "notice");
  const user = snap.thread.find((i) => i.kind === "user");
  assert.equal(user.text, PROMPT);
  const tool = snap.thread.find((i) => i.kind === "tool");
  assert.ok(tool, "bloc outil présent");
  assert.equal(tool.tool, "fs.write");
  assert.equal(tool.callId, 1);
  assert.equal(tool.status, "awaiting_confirm");
  assert.equal(tool.open, false, "bloc replié par défaut");
  assert.equal(tool.args.path, "/home/user/notes.md");
  assert.equal(tool.args.mode, "overwrite");
  assert.deepEqual(snap.awaitingConfirm, {
    callId: 1,
    tool: "fs.write",
    args: tool.args,
    effect: "mutating",
  });
  assert.equal(snap.runState, "awaiting_confirm");
  assert.equal(snap.streaming, false);
  // l'assistant a streamé son texte d'introduction avant l'outil
  const intro = snap.thread.filter((i) => i.kind === "assistant").map((i) => i.text).join("");
  assert.equal(intro, "Je vais créer le fichier /home/user/notes.md.");

  // un second envoi pendant le tour est refusé côté contrôleur
  assert.deepEqual(c.send("encore"), { sent: false, reason: "busy" });

  // le SHELL (ici le test) approuve via le bridge
  bridge.confirm(1, true);
  snap = c.snapshot();
  const toolAfter = snap.thread.find((i) => i.kind === "tool");
  assert.equal(toolAfter.status, "ok");
  assert.equal(toolAfter.result.ok, true);
  assert.equal(toolAfter.result.bytes, 30);
  assert.equal(snap.awaitingConfirm, null);
  assert.equal(snap.runState, "idle");
  assert.equal(snap.streaming, false);
  assert.equal(snap.lastDone.reason, "final");
  assert.equal(snap.lastDone.turns, 2);
  assert.equal(snap.audit.length, 1);
  assert.equal(snap.audit[0].decision, "confirmed");
  assert.equal(snap.audit[0].ok, true);
  assert.equal(snap.audit[0].summary.path, "/home/user/notes.md");
  const finalText = snap.thread.filter((i) => i.kind === "assistant").map((i) => i.text).join("");
  assert.ok(finalText.includes("C'est fait — fs.write : /home/user/notes.md (30 octets)."));
  c.dispose();
});

test("refus de confirmation → outil en échec + audit denied, aucune action", () => {
  const bridge = new MockAgentBridge();
  const c = new AssistantController(bridge);
  c.configure({ provider: "mock" });
  c.send(PROMPT);
  bridge.confirm(1, false);
  const snap = c.snapshot();
  const tool = snap.thread.find((i) => i.kind === "tool");
  assert.equal(tool.status, "error");
  assert.equal(tool.result.ok, false);
  assert.equal(tool.result.bytes, 0);
  assert.equal(snap.audit.length, 1);
  assert.equal(snap.audit[0].decision, "denied");
  assert.equal(snap.audit[0].ok, false);
  assert.equal(snap.audit[0].error, "TOOL_DENIED");
  const finalText = snap.thread.filter((i) => i.kind === "assistant").map((i) => i.text).join("");
  assert.ok(finalText.includes("Action refusée (TOOL_DENIED)"));
  c.dispose();
});

test("prompt hors script mock → réponse fixe, aucun outil", () => {
  const bridge = new MockAgentBridge();
  const c = new AssistantController(bridge);
  c.configure({ provider: "mock" });
  c.send("bonjour");
  const snap = c.snapshot();
  assert.equal(snap.thread.some((i) => i.kind === "tool"), false);
  assert.equal(snap.audit.length, 0);
  assert.equal(snap.lastDone.reason, "final");
  assert.equal(snap.lastDone.turns, 1);
  assert.equal(snap.runState, "idle");
  c.dispose();
});

test("annulation pendant la confirmation → agent.done cancelled", () => {
  const bridge = new MockAgentBridge();
  const c = new AssistantController(bridge);
  c.configure({ provider: "mock" });
  c.send(PROMPT);
  assert.equal(c.snapshot().runState, "awaiting_confirm");
  c.cancel();
  const snap = c.snapshot();
  assert.equal(snap.lastDone.reason, "cancelled");
  assert.equal(snap.runState, "idle");
  assert.equal(snap.awaitingConfirm, null);
  assert.equal(snap.cancelRequested, false);
  assert.ok(snap.thread.some((i) => i.kind === "notice" && i.text === "Tour annulé."));
  c.dispose();
});

test("agent.error → notice d'erreur + lastError", () => {
  const bridge = new MockAgentBridge();
  const c = new AssistantController(bridge);
  c.configure({ provider: "mock" });
  c.handleEvent("agent.error", { session: "main", code: "LLM_HTTP_401", message: "HTTP 401" });
  const snap = c.snapshot();
  assert.equal(snap.lastError, "LLM_HTTP_401");
  assert.ok(snap.thread.some((i) => i.kind === "notice" && i.level === "error" && i.text.includes("LLM_HTTP_401")));
  c.dispose();
});

test("audit dédupliqué par seq + chargement depuis le bridge", () => {
  const bridge = new SpyBridge();
  const c = new AssistantController(bridge);
  const entry = {
    seq: 3, ts_ms: 1, session: "main", turn: 1, tool: "fs.read", args_digest: "sha256:" + "a".repeat(64),
    effect: "read_only", decision: "auto", ok: true, duration_ms: 0, error: null, summary: { path: "/x" },
  };
  c.handleEvent("agent.audit", entry);
  c.handleEvent("agent.audit", entry);
  assert.equal(c.snapshot().audit.length, 1);
  bridge.audit = [entry, { ...entry, seq: 4, tool: "fs.write", decision: "confirmed" }];
  c.loadAudit();
  assert.equal(c.snapshot().audit.length, 2);
  assert.equal(c.snapshot().audit[1].seq, 4);
  c.dispose();
});

test("réglages provider : clé API stockée seulement avec consentement, jamais dans le snapshot", () => {
  const storage = createMemoryStorage();
  const keyStore = createLocalStorageKeyStore(storage);
  const bridge = new SpyBridge();
  const c = new AssistantController(bridge, { keyStore });

  // sans consentement → refus, rien dans localStorage
  const r1 = c.configure({ provider: "openai_compat", apiKey: "sk-secret-1234", rememberKey: true, consent: false });
  assert.equal(r1.ok, false);
  assert.equal(storage.getItem("webos.llm_key.openai_compat"), null);
  assert.equal(storage.getItem("webos.llm_key_consent.openai_compat"), null);
  assert.equal(c.snapshot().hasStoredKey, false);

  // avec consentement → stockée sous webos.llm_key.openai_compat + configurée
  const r2 = c.configure({ provider: "openai_compat", model: "mon-modele", baseUrl: "https://api.exemple/v1", apiKey: "sk-secret-1234", rememberKey: true, consent: true });
  assert.equal(r2.ok, true);
  assert.equal(storage.getItem("webos.llm_key.openai_compat"), "sk-secret-1234");
  assert.equal(storage.getItem("webos.llm_key_consent.openai_compat"), "1");
  const cfgCall = bridge.calls.filter((x) => x.op === "configure").pop();
  assert.equal(cfgCall.cfg.provider, "openai_compat");
  assert.equal(cfgCall.cfg.model, "mon-modele");
  assert.equal(cfgCall.cfg.base_url, "https://api.exemple/v1");
  assert.equal(cfgCall.cfg.api_key, "sk-secret-1234");
  assert.equal(cfgCall.cfg.session, "main");

  // masquée dans le snapshot, clé brute absente
  assert.equal(c.snapshot().maskedKey, "••••1234");
  assert.equal(c.snapshot().hasStoredKey, true);
  assert.equal(JSON.stringify(c.snapshot()).includes("sk-secret-1234"), false);

  // oublier la clé → localStorage vidé
  c.forgetKey();
  assert.equal(storage.getItem("webos.llm_key.openai_compat"), null);
  assert.equal(c.snapshot().hasStoredKey, false);

  // reconfiguration sans saisie : la clé stockée est rechargée
  storage.setItem("webos.llm_key.openai_compat", "sk-reloaded-9999");
  c.configure({ provider: "openai_compat" });
  const cfg2 = bridge.calls.filter((x) => x.op === "configure").pop();
  assert.equal(cfg2.cfg.api_key, "sk-reloaded-9999");
  assert.equal(c.snapshot().maskedKey, "••••9999");
  c.dispose();
});

test("toggleTool replie/déplie un bloc", () => {
  const bridge = new MockAgentBridge();
  const c = new AssistantController(bridge);
  c.configure({ provider: "mock" });
  c.send(PROMPT);
  const tool = c.snapshot().thread.find((i) => i.kind === "tool");
  assert.equal(tool.open, false);
  c.toggleTool(tool.id);
  assert.equal(c.snapshot().thread.find((i) => i.kind === "tool").open, true);
  c.toggleTool(tool.id);
  assert.equal(c.snapshot().thread.find((i) => i.kind === "tool").open, false);
  c.dispose();
});

test("constantes clé API conformes §8.5", () => {
  assert.ok(API_KEY_WARNING.includes("lisible par tout script exécuté sur cette origine"));
  assert.ok(API_KEY_WARNING.includes("clé dédiée avec quota"));
  assert.equal(maskKey("sk-abcdefgh"), "••••efgh");
  assert.equal(maskKey(null), "");
  assert.equal(maskKey("abc"), "••••");
});
