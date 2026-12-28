//! Runtime d'agent (§5.9) : boucle plan → action → observation, historique,
//! streaming, garde-fous (confirmation + audit), budgets, providers et outils.
//!
//! Implémente [`kernel::AgentBackend`] : le noyau délègue les syscalls
//! `0x50`–`0x55` et le pas de temps de la tâche `agent.session`. Tous les
//! effets passent par les syscalls du noyau avec l'origine de cette tâche
//! (capacités `fs.read`, `fs.write`, `term.exec`, `ui.control`, `net.llm`).

use std::collections::{HashMap, VecDeque};

use kernel::scheduler::StepOutcome;
use kernel::{AgentBackend, Kernel, Origin};
use serde_json::{json, Value};
use sys_api::{
    Capability, ChannelId, EffectClass, Errno, HostCallId, Pid, SysError, SysResult, SC,
};

use crate::provider::{LlmProvider, MockLlm, OpenAiCompat, ScriptedLlm};
use crate::schema;
use crate::sha256::{args_digest, raw_digest};
use crate::tools::{audit_error_code, Tool, ToolCtx, ToolRegistry};
use crate::types::{
    effect_json, estimate_tokens, tool_timed_out, AgentLimits, AgentRunState, AuditEntry,
    ChatMessage, LlmErrorCode, LlmEvent, LlmRequest, ToolCall, ToolResult, Usage,
};

/// Timeout de confirmation humaine (§5.8.3) : 120 s → refus automatique.
pub const CONFIRM_TIMEOUT_MS: u64 = 120_000;
/// Délai avant retry unique sur HTTP 429 (§5.9).
pub const RATE_LIMIT_RETRY_MS: u64 = 2_000;
/// Session unique en v1 (§5.6 0x50).
pub const MAIN_SESSION: &str = "main";
/// Texte remplaçant le contenu d'un vieux message `Tool` lors de la troncature.
pub const TRUNCATED_TOOL_MARKER: &str = "[sortie tronquée]";
/// Taille max de `agent_send.text` (§5.6 0x51).
pub const MAX_USER_TEXT_BYTES: usize = 8 * 1024;

/// Prompt système par défaut de l'assistant webos.
pub const SYSTEM_PROMPT: &str = "Tu es l'assistant intégré à webos, un OS qui tourne dans le navigateur. \
Tu agis sur le système uniquement via les outils fournis (chemins absolus, ex. /home/user/notes.md). \
Les écritures (fs.write), commandes (term.exec) et actions réseau exigent la confirmation explicite de l'utilisateur ; \
les notifications (5/min) et ouvertures d'app (3/min) sont limitées en débit. \
Réponds en français, de façon concise et factuelle. N'invente jamais un résultat d'outil ; \
si un outil échoue, lis l'erreur et adapte-toi (au plus une nouvelle tentative).";

#[derive(Debug, Clone)]
struct InflightLlm {
    call_id: HostCallId,
    issued_uptime_ms: u64,
}

#[derive(Debug, Clone)]
struct ConfirmState {
    call_id: u64,
    deadline_uptime_ms: u64,
    response: Option<bool>,
}

#[derive(Debug, Clone)]
struct ActiveTool {
    call_id: u64,
    call: ToolCall,
    args: Value,
    effect: EffectClass,
    digest: String,
    summary: Value,
}

struct Session {
    session: String,
    pid: Pid,
    inbox: ChannelId,
    provider: Box<dyn LlmProvider>,
    model: String,
    api_key: String,
    auto_approve: Vec<EffectClass>,
    limits: AgentLimits,
    state: AgentRunState,
    queued: bool,
    history: Vec<ChatMessage>,
    turn: u32,
    tool_calls: u32,
    bad_tool_calls: u32,
    consecutive_errors: u32,
    rate_retries_left: u32,
    assistant_text: String,
    pending_calls: VecDeque<ToolCall>,
    llm_events: Vec<LlmEvent>,
    llm_inflight: Option<InflightLlm>,
    retry_at: Option<u64>,
    needs_request: bool,
    current: Option<ActiveTool>,
    confirm: Option<ConfirmState>,
    cancel_requested: bool,
    rate_notify: VecDeque<u64>,
    rate_open: VecDeque<u64>,
    tool_call_seq: u64,
    audit_seq: u64,
    audit_seeded: bool,
    usage_prompt: u32,
    usage_completion: u32,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("session", &self.session)
            .field("pid", &self.pid)
            .field("provider", &self.provider.id())
            .field("api_key", &"<masquée>")
            .field("state", &self.state)
            .field("turn", &self.turn)
            .finish()
    }
}

enum Step {
    Progress,
    Yield,
}

/// Runtime d'agent enregistré comme backend du noyau.
pub struct AgentRuntime {
    sessions: HashMap<String, Session>,
    tools: ToolRegistry,
    mock_script: VecDeque<ScriptedTurn>,
}

type ScriptedTurn = crate::provider::scripted::ScriptedTurn;

impl Default for AgentRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentRuntime {
    /// Nouveau runtime (aucune session ; providers construits sur `agent_configure`).
    #[must_use]
    pub fn new() -> Self {
        Self {
            sessions: HashMap::new(),
            tools: ToolRegistry::v1(),
            mock_script: VecDeque::new(),
        }
    }

    /// Remplace le provider `mock` par un script déterministe (tests).
    #[must_use]
    pub fn with_mock_script(mut self, turns: Vec<ScriptedTurn>) -> Self {
        self.mock_script = turns.into();
        self
    }

    /// Accès lecture seule aux outils (catalogue).
    #[must_use]
    pub fn tools(&self) -> &ToolRegistry {
        &self.tools
    }

    /// Nombre de sessions actives.
    #[must_use]
    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }

    fn session_key(&self) -> &'static str {
        MAIN_SESSION
    }

    fn build_provider(
        &mut self,
        provider: &str,
        base_url: &str,
        model: &str,
        api_key: &str,
        timeout_ms: u64,
    ) -> Box<dyn LlmProvider> {
        match provider {
            "mock" => {
                if self.mock_script.is_empty() {
                    Box::new(MockLlm::new())
                } else {
                    Box::new(ScriptedLlm::new(self.mock_script.drain(..).collect()))
                }
            }
            _ => Box::new(OpenAiCompat::new(base_url, model, api_key, timeout_ms)),
        }
    }

    fn audit_entries(k: &Kernel, limit: Option<u32>, since_seq: Option<u64>) -> SysResult<Value> {
        let lim = match limit {
            Some(0) => return Err(SysError::new(Errno::Einval, "limit doit être >= 1")),
            Some(l) if l > 500 => 500,
            Some(l) => l as usize,
            None => 50,
        };
        let mut entries: Vec<AuditEntry> = k
            .audit_lines()
            .iter()
            .filter_map(|l| serde_json::from_str::<AuditEntry>(l).ok())
            .filter(|e| since_seq.is_none_or(|s| e.seq > s))
            .collect();
        entries.sort_by_key(|e| e.seq);
        let start = entries.len().saturating_sub(lim);
        Ok(json!({ "entries": entries[start..].to_vec() }))
    }
}

// ---- helpers d'émission ----

fn emit_agent(k: &mut Kernel, topic: &str, payload: Value) {
    let _ = k.agent_event(topic, payload);
}

// ---- boucle d'état ----

fn step_session(s: &mut Session, tools: &ToolRegistry, k: &mut Kernel) -> Step {
    if s.cancel_requested {
        s.cancel_requested = false;
        cancel_active(s, k);
        return Step::Yield;
    }
    match s.state {
        AgentRunState::Idle => step_idle(s, k),
        AgentRunState::Thinking => step_thinking(s, k, tools),
        AgentRunState::ToolPending => step_tool_pending(s, tools, k),
        AgentRunState::AwaitingConfirm => step_awaiting_confirm(s, tools, k),
        AgentRunState::RunningTool => {
            s.state = AgentRunState::ToolPending;
            Step::Progress
        }
    }
}

fn start_turn(s: &mut Session, text: String) {
    s.history.push(ChatMessage::User { content: text });
    s.turn = 0;
    s.tool_calls = 0;
    s.bad_tool_calls = 0;
    s.consecutive_errors = 0;
    s.rate_retries_left = 1;
    s.assistant_text.clear();
    s.pending_calls.clear();
    s.llm_events.clear();
    s.llm_inflight = None;
    s.retry_at = None;
    s.needs_request = true;
    s.state = AgentRunState::Thinking;
    s.queued = false;
}

fn step_idle(s: &mut Session, k: &mut Kernel) -> Step {
    let mut received: Option<String> = None;
    while let Ok(v) = k.syscall_as(
        s.pid,
        SC::CHANNEL_RECV,
        json!({ "channel": s.inbox, "block": false }),
    ) {
        let Some(msg) = v.get("message").filter(|m| m.is_object()) else {
            break;
        };
        if msg.get("kind").and_then(Value::as_str) != Some("agent.user_message") {
            continue;
        }
        let text = msg
            .get("payload")
            .and_then(|p| p.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        received = Some(text);
        break;
    }
    if let Some(text) = received {
        start_turn(s, text);
        Step::Progress
    } else {
        s.queued = false;
        Step::Yield
    }
}

fn step_thinking(s: &mut Session, k: &mut Kernel, tools: &ToolRegistry) -> Step {
    // 1. hostcall http.fetch en attente : timeout ou deltas partiels ?
    if let Some(inflight) = s.llm_inflight.clone() {
        if k.uptime().saturating_sub(inflight.issued_uptime_ms) > s.limits.timeout_llm_ms {
            s.provider.cancel();
            s.llm_inflight = None;
            s.llm_events.push(LlmEvent::Error {
                code: LlmErrorCode::Timeout,
                message: format!("délai LLM dépassé ({} ms)", s.limits.timeout_llm_ms),
            });
        } else if s.llm_events.is_empty() {
            return Step::Yield;
        }
    }
    // 2. retry 429 programmé
    if s.llm_inflight.is_none() && s.llm_events.is_empty() {
        if let Some(at) = s.retry_at {
            if k.uptime() < at {
                return Step::Yield;
            }
            s.retry_at = None;
            return dispatch_llm_request(s, tools, k, false);
        }
    }
    // 3. événements LLM à traiter
    if !s.llm_events.is_empty() {
        let events = std::mem::take(&mut s.llm_events);
        return apply_llm_events(s, k, events);
    }
    // 4. nouvelle requête demandée
    if s.needs_request {
        s.needs_request = false;
        return dispatch_llm_request(s, tools, k, true);
    }
    Step::Yield
}

fn dispatch_llm_request(
    s: &mut Session,
    tools: &ToolRegistry,
    k: &mut Kernel,
    count_turn: bool,
) -> Step {
    if count_turn {
        if s.turn >= s.limits.max_turns {
            emit_agent(
                k,
                "agent.error",
                json!({
                    "session": s.session,
                    "code": "MAX_TURNS",
                    "message": format!("budget max_turns={} atteint", s.limits.max_turns)
                }),
            );
            finish_turn(s, k, "max_turns");
            return Step::Yield;
        }
        s.turn += 1;
    }
    if count_turn {
        emit_agent(
            k,
            "agent.step",
            json!({ "session": s.session, "turn": s.turn }),
        );
    }
    truncate_context(&mut s.history, s.limits.max_context_tokens);
    let req = LlmRequest {
        model: s.model.clone(),
        messages: s.history.clone(),
        tools: tools.specs(),
        max_tokens: s.limits.max_output_tokens,
        stream: true,
    };
    let mut events: Vec<LlmEvent> = Vec::new();
    let res = s.provider.complete(k, &req, &mut |ev| events.push(ev));
    if let Err(code) = res {
        if !events.iter().any(|e| matches!(e, LlmEvent::Error { .. })) {
            events.push(LlmEvent::Error {
                code,
                message: "erreur provider".to_string(),
            });
        }
    }
    s.llm_events.extend(events);
    if s.provider.is_pending() {
        if let Some(cid) = s.provider.pending_call() {
            s.llm_inflight = Some(InflightLlm {
                call_id: cid,
                issued_uptime_ms: k.uptime(),
            });
        }
    }
    Step::Progress
}

fn apply_llm_events(s: &mut Session, k: &mut Kernel, events: Vec<LlmEvent>) -> Step {
    let mut done_usage: Option<Usage> = None;
    let mut error: Option<(LlmErrorCode, String)> = None;
    for ev in events {
        match ev {
            LlmEvent::Delta(d) => {
                if !d.is_empty() {
                    s.assistant_text.push_str(&d);
                    emit_agent(
                        k,
                        "agent.token",
                        json!({ "session": s.session, "delta": d }),
                    );
                }
            }
            LlmEvent::ToolCalls(calls) => s.pending_calls.extend(calls),
            LlmEvent::Done { usage } => done_usage = Some(usage),
            LlmEvent::Error { code, message } => error = Some((code, message)),
        }
    }
    if let Some((code, message)) = error {
        return handle_llm_error(s, k, code, &message);
    }
    if let Some(usage) = done_usage {
        s.usage_prompt = s.usage_prompt.saturating_add(usage.prompt_tokens);
        s.usage_completion = s.usage_completion.saturating_add(usage.completion_tokens);
        s.llm_inflight = None;
        if s.pending_calls.is_empty() {
            let text = std::mem::take(&mut s.assistant_text);
            s.history.push(ChatMessage::Assistant {
                content: Some(text),
                tool_calls: vec![],
            });
            finish_turn(s, k, "final");
            return Step::Yield;
        }
        let calls: Vec<ToolCall> = s.pending_calls.iter().cloned().collect();
        let text = if s.assistant_text.is_empty() {
            None
        } else {
            Some(std::mem::take(&mut s.assistant_text))
        };
        s.history.push(ChatMessage::Assistant {
            content: text,
            tool_calls: calls,
        });
        s.consecutive_errors = 0;
        s.state = AgentRunState::ToolPending;
        return Step::Progress;
    }
    // uniquement des deltas : la réponse n'est pas terminée
    Step::Yield
}

fn handle_llm_error(s: &mut Session, k: &mut Kernel, code: LlmErrorCode, message: &str) -> Step {
    s.llm_inflight = None;
    s.consecutive_errors += 1;
    let agent_code = code.agent_code(message);
    emit_agent(
        k,
        "agent.error",
        json!({ "session": s.session, "code": agent_code, "message": message }),
    );
    if code == LlmErrorCode::RateLimited && s.rate_retries_left > 0 {
        s.rate_retries_left -= 1;
        s.retry_at = Some(k.uptime().saturating_add(RATE_LIMIT_RETRY_MS));
        return Step::Yield;
    }
    finish_turn(s, k, "error");
    Step::Yield
}

fn finish_turn(s: &mut Session, k: &mut Kernel, reason: &str) {
    let turns = s.turn;
    emit_agent(
        k,
        "agent.done",
        json!({ "session": s.session, "reason": reason, "turns": turns }),
    );
    s.state = AgentRunState::Idle;
    s.needs_request = false;
    s.llm_inflight = None;
    s.retry_at = None;
    s.pending_calls.clear();
    s.current = None;
    s.confirm = None;
    s.assistant_text.clear();
    s.llm_events.clear();
    s.turn = 0;
    s.tool_calls = 0;
    s.bad_tool_calls = 0;
    s.queued = false;
    if reason == "final" {
        s.consecutive_errors = 0;
    }
}

fn step_tool_pending(s: &mut Session, tools: &ToolRegistry, k: &mut Kernel) -> Step {
    let Some(call) = s.pending_calls.pop_front() else {
        s.state = AgentRunState::Thinking;
        s.needs_request = true;
        return Step::Progress;
    };
    if s.tool_calls >= s.limits.max_tool_calls {
        emit_agent(
            k,
            "agent.error",
            json!({
                "session": s.session,
                "code": "MAX_TOOL_CALLS",
                "message": format!("budget max_tool_calls={} atteint", s.limits.max_tool_calls)
            }),
        );
        finish_turn(s, k, "max_turns");
        return Step::Yield;
    }
    s.tool_calls += 1;
    s.tool_call_seq += 1;
    let call_id = s.tool_call_seq;

    let parsed = serde_json::from_str::<Value>(&call.args_json);
    let args_for_event = match &parsed {
        Ok(v) => v.clone(),
        Err(_) => Value::String(call.args_json.clone()),
    };
    emit_agent(
        k,
        "agent.tool.call",
        json!({ "session": s.session, "call_id": call_id, "tool": call.name, "args": args_for_event }),
    );

    let Some(tool) = tools.get(&call.name) else {
        let result = ToolResult::err(
            "TOOL_NOT_FOUND",
            format!("outil inconnu : {}", call.name),
            json!({}),
        );
        let digest = match &parsed {
            Ok(v) => args_digest(v),
            Err(_) => raw_digest(&call.args_json),
        };
        s.bad_tool_calls += 1;
        finish_tool_result(
            s,
            k,
            &call,
            None,
            call_id,
            &Value::Null,
            &digest,
            EffectClass::ReadOnly,
            "error",
            result,
            0,
        );
        return after_bad_tool_call(s, k);
    };

    let args = match &parsed {
        Ok(v) => v.clone(),
        Err(e) => {
            let digest = raw_digest(&call.args_json);
            let summary = tool.summarize(&Value::Null);
            let result = ToolResult::err(
                "TOOL_BAD_ARGS",
                format!("arguments JSON invalides : {e}"),
                summary,
            );
            s.bad_tool_calls += 1;
            finish_tool_result(
                s,
                k,
                &call,
                Some(tool),
                call_id,
                &Value::Null,
                &digest,
                tool.effect(),
                "error",
                result,
                0,
            );
            return after_bad_tool_call(s, k);
        }
    };
    let digest = args_digest(&args);
    if let Err(msg) = schema::validate(&tool.schema(), &args) {
        let summary = tool.summarize(&args);
        let result = ToolResult::err("TOOL_BAD_ARGS", msg, summary);
        s.bad_tool_calls += 1;
        finish_tool_result(
            s,
            k,
            &call,
            Some(tool),
            call_id,
            &args,
            &digest,
            tool.effect(),
            "error",
            result,
            0,
        );
        return after_bad_tool_call(s, k);
    }
    s.bad_tool_calls = 0;

    let effect = tool.effect();
    match effect {
        EffectClass::ReadOnly => {
            execute_tool_now(s, k, tool, &call, call_id, &args, &digest, effect, "auto")
        }
        EffectClass::UiControl => {
            if let Some((max, window_ms)) = tool.rate_limit() {
                let now = k.uptime();
                let window = if tool.name() == "ui.notify" {
                    &mut s.rate_notify
                } else {
                    &mut s.rate_open
                };
                while window
                    .front()
                    .is_some_and(|t| now.saturating_sub(*t) >= window_ms)
                {
                    window.pop_front();
                }
                if window.len() >= max {
                    let summary = tool.summarize(&args);
                    let result = ToolResult::err(
                        "TOOL_DENIED",
                        "rate_limited : quota d'actions UI atteint (réessayez dans une minute)",
                        summary,
                    );
                    return finish_tool_result(
                        s,
                        k,
                        &call,
                        Some(tool),
                        call_id,
                        &args,
                        &digest,
                        effect,
                        "denied",
                        result,
                        0,
                    );
                }
                window.push_back(now);
            }
            execute_tool_now(s, k, tool, &call, call_id, &args, &digest, effect, "auto")
        }
        EffectClass::Mutating | EffectClass::Network => {
            if s.auto_approve.contains(&effect) {
                execute_tool_now(s, k, tool, &call, call_id, &args, &digest, effect, "auto")
            } else {
                let summary = tool.summarize(&args);
                s.current = Some(ActiveTool {
                    call_id,
                    call,
                    args: args.clone(),
                    effect,
                    digest,
                    summary,
                });
                s.confirm = Some(ConfirmState {
                    call_id,
                    deadline_uptime_ms: k.uptime().saturating_add(CONFIRM_TIMEOUT_MS),
                    response: None,
                });
                s.state = AgentRunState::AwaitingConfirm;
                emit_agent(
                    k,
                    "agent.confirm.requested",
                    json!({
                        "session": s.session,
                        "call_id": call_id,
                        "tool": tool.name(),
                        "args": args,
                        "effect": effect_json(effect)
                    }),
                );
                Step::Yield
            }
        }
    }
}

fn after_bad_tool_call(s: &mut Session, k: &mut Kernel) -> Step {
    if s.bad_tool_calls >= 2 {
        emit_agent(
            k,
            "agent.error",
            json!({
                "session": s.session,
                "code": "BAD_TOOL_CALL",
                "message": "2 appels d'outils invalides consécutifs"
            }),
        );
        finish_turn(s, k, "error");
        return Step::Yield;
    }
    Step::Progress
}

#[allow(clippy::too_many_arguments)]
fn execute_tool_now(
    s: &mut Session,
    k: &mut Kernel,
    tool: &dyn Tool,
    call: &ToolCall,
    call_id: u64,
    args: &Value,
    digest: &str,
    effect: EffectClass,
    decision: &str,
) -> Step {
    let summary = tool.summarize(args);
    let start = k.uptime();
    let session_name = s.session.clone();
    let pid = s.pid;
    let mut result = {
        let mut ctx = ToolCtx {
            kernel: k,
            pid,
            session: &session_name,
        };
        tool.call(&mut ctx, args.clone())
    };
    let duration = k.uptime().saturating_sub(start);
    if tool_timed_out(duration, s.limits.timeout_tool_ms) {
        result = ToolResult::err(
            "TOOL_TIMEOUT",
            format!("outil > {} ms", s.limits.timeout_tool_ms),
            summary,
        );
    }
    let duration_ms = u32::try_from(duration).unwrap_or(u32::MAX);
    finish_tool_result(
        s,
        k,
        call,
        Some(tool),
        call_id,
        args,
        digest,
        effect,
        decision,
        result,
        duration_ms,
    )
}

fn step_awaiting_confirm(s: &mut Session, tools: &ToolRegistry, k: &mut Kernel) -> Step {
    let Some(conf) = s.confirm.as_ref() else {
        s.state = AgentRunState::ToolPending;
        return Step::Progress;
    };
    let response = conf.response;
    let expired = k.uptime() > conf.deadline_uptime_ms;
    if response.is_none() && !expired {
        return Step::Yield;
    }
    let _ = s.confirm.take();
    let Some(active) = s.current.take() else {
        s.state = AgentRunState::ToolPending;
        return Step::Progress;
    };
    let Some(tool) = tools.get(&active.call.name) else {
        s.state = AgentRunState::ToolPending;
        return Step::Progress;
    };
    let step = if response == Some(true) {
        s.state = AgentRunState::RunningTool;
        let start = k.uptime();
        let session_name = s.session.clone();
        let pid = s.pid;
        let mut result = {
            let mut ctx = ToolCtx {
                kernel: k,
                pid,
                session: &session_name,
            };
            tool.call(&mut ctx, active.args.clone())
        };
        let duration = k.uptime().saturating_sub(start);
        if tool_timed_out(duration, s.limits.timeout_tool_ms) {
            result = ToolResult::err(
                "TOOL_TIMEOUT",
                format!("outil > {} ms", s.limits.timeout_tool_ms),
                active.summary.clone(),
            );
        }
        let duration_ms = u32::try_from(duration).unwrap_or(u32::MAX);
        finish_tool_result(
            s,
            k,
            &active.call,
            Some(tool),
            active.call_id,
            &active.args,
            &active.digest,
            active.effect,
            "confirmed",
            result,
            duration_ms,
        )
    } else if response.is_none() {
        let result = ToolResult::err(
            "TOOL_DENIED",
            format!(
                "timeout : confirmation non répondue sous {} s",
                CONFIRM_TIMEOUT_MS / 1000
            ),
            active.summary.clone(),
        );
        finish_tool_result(
            s,
            k,
            &active.call,
            Some(tool),
            active.call_id,
            &active.args,
            &active.digest,
            active.effect,
            "timeout",
            result,
            0,
        )
    } else {
        let result = ToolResult::err(
            "TOOL_DENIED",
            "refusé par l'utilisateur",
            active.summary.clone(),
        );
        finish_tool_result(
            s,
            k,
            &active.call,
            Some(tool),
            active.call_id,
            &active.args,
            &active.digest,
            active.effect,
            "denied",
            result,
            0,
        )
    };
    s.state = AgentRunState::ToolPending;
    step
}

#[allow(clippy::too_many_arguments)]
fn finish_tool_result(
    s: &mut Session,
    k: &mut Kernel,
    call: &ToolCall,
    tool: Option<&dyn Tool>,
    call_id: u64,
    args: &Value,
    digest: &str,
    effect: EffectClass,
    decision: &str,
    result: ToolResult,
    duration_ms: u32,
) -> Step {
    s.history.push(ChatMessage::Tool {
        call_id: call.id.clone(),
        name: call.name.clone(),
        content: result.content.clone(),
    });
    emit_agent(
        k,
        "agent.tool.result",
        json!({
            "session": s.session,
            "call_id": call_id,
            "tool": call.name,
            "ok": result.ok,
            "duration_ms": duration_ms,
            "bytes": result.content.len()
        }),
    );
    let tool_name = tool.map_or_else(|| call.name.clone(), |t| t.name().to_string());
    let error = result.error.as_ref().map(audit_error_code);
    let summary =
        if result.audit.is_object() && result.audit.as_object().is_some_and(|o| !o.is_empty()) {
            result.audit.clone()
        } else if let Some(t) = tool {
            t.summarize(args)
        } else {
            json!({})
        };
    record_audit(
        s,
        k,
        &tool_name,
        digest,
        effect,
        decision,
        result.ok,
        duration_ms,
        error,
        summary,
    );
    Step::Progress
}

#[allow(clippy::too_many_arguments)]
fn record_audit(
    s: &mut Session,
    k: &mut Kernel,
    tool: &str,
    digest: &str,
    effect: EffectClass,
    decision: &str,
    ok: bool,
    duration_ms: u32,
    error: Option<String>,
    summary: Value,
) {
    if !s.audit_seeded {
        s.audit_seq = k
            .audit_lines()
            .iter()
            .filter_map(|l| serde_json::from_str::<AuditEntry>(l).ok())
            .map(|e| e.seq)
            .max()
            .unwrap_or(0);
        s.audit_seeded = true;
    }
    s.audit_seq += 1;
    let entry = AuditEntry {
        seq: s.audit_seq,
        ts_ms: k.wall(),
        session: s.session.clone(),
        turn: s.turn,
        tool: tool.to_string(),
        args_digest: digest.to_string(),
        effect: effect_json(effect).to_string(),
        decision: decision.to_string(),
        ok,
        duration_ms,
        error,
        summary,
    };
    let line = serde_json::to_string(&entry).unwrap_or_default();
    let _ = k.audit_append(&line);
    let payload = serde_json::to_value(&entry).unwrap_or_else(|_| json!({}));
    let _ = k.agent_event("agent.audit", payload);
}

fn cancel_active(s: &mut Session, k: &mut Kernel) {
    match s.state {
        AgentRunState::Idle => {
            if s.queued {
                // message accepté mais pas encore traité : le retirer de l'inbox
                let _ = k.syscall_as(
                    s.pid,
                    SC::CHANNEL_RECV,
                    json!({ "channel": s.inbox, "block": false }),
                );
                finish_turn(s, k, "cancelled");
            }
        }
        AgentRunState::Thinking | AgentRunState::ToolPending | AgentRunState::RunningTool => {
            s.provider.cancel();
            s.llm_inflight = None;
            s.retry_at = None;
            s.pending_calls.clear();
            let partial = std::mem::take(&mut s.assistant_text);
            if !partial.is_empty() && s.state == AgentRunState::Thinking {
                s.history.push(ChatMessage::Assistant {
                    content: Some(partial),
                    tool_calls: vec![],
                });
            }
            finish_turn(s, k, "cancelled");
        }
        AgentRunState::AwaitingConfirm => {
            if let Some(active) = s.current.take() {
                let result = ToolResult::err(
                    "TOOL_CANCELLED",
                    "session annulée pendant la confirmation",
                    active.summary.clone(),
                );
                s.history.push(ChatMessage::Tool {
                    call_id: active.call.id.clone(),
                    name: active.call.name.clone(),
                    content: result.content.clone(),
                });
                emit_agent(
                    k,
                    "agent.tool.result",
                    json!({
                        "session": s.session,
                        "call_id": active.call_id,
                        "tool": active.call.name,
                        "ok": false,
                        "duration_ms": 0,
                        "bytes": result.content.len()
                    }),
                );
                record_audit(
                    s,
                    k,
                    &active.call.name,
                    &active.digest,
                    active.effect,
                    "denied",
                    false,
                    0,
                    Some("TOOL_CANCELLED".to_string()),
                    active.summary.clone(),
                );
            }
            s.confirm = None;
            s.pending_calls.clear();
            finish_turn(s, k, "cancelled");
        }
    }
}

// ---- troncature du contexte ----

/// Tronque `history` pour tenir sous `max_context_tokens` (§5.9).
/// Étape 1 : remplace le contenu des messages `Tool` les plus anciens par
/// `[sortie tronquée]`. Étape 2 : supprime les paires
/// assistant(tool_calls)/tool les plus anciennes. Ne supprime **jamais** le
/// message `System` ni le dernier message `User`.
pub fn truncate_context(history: &mut Vec<ChatMessage>, max_context_tokens: u32) {
    let max = max_context_tokens as usize;
    if (estimate_tokens(history) as usize) <= max {
        return;
    }
    // Étape 1 : sorties d'outils (les plus anciennes d'abord).
    for i in 0..history.len() {
        if (estimate_tokens(history) as usize) <= max {
            return;
        }
        if let ChatMessage::Tool { content, .. } = &mut history[i] {
            if content != TRUNCATED_TOOL_MARKER {
                *content = TRUNCATED_TOOL_MARKER.to_string();
            }
        }
    }
    // Étape 2 : paires assistant/tool les plus anciennes hors tour courant.
    loop {
        if (estimate_tokens(history) as usize) <= max {
            return;
        }
        let last_user_idx = history
            .iter()
            .rposition(|m| matches!(m, ChatMessage::User { .. }));
        let Some(ai) = history.iter().position(
            |m| matches!(m, ChatMessage::Assistant { tool_calls, .. } if !tool_calls.is_empty()),
        ) else {
            return;
        };
        if last_user_idx.is_some_and(|u| ai > u) {
            return;
        }
        let mut end = ai + 1;
        while end < history.len() && matches!(history[end], ChatMessage::Tool { .. }) {
            end += 1;
        }
        history.drain(ai..end);
    }
}

// ---- impl AgentBackend ----

impl AgentBackend for AgentRuntime {
    fn configure(&mut self, k: &mut Kernel, args: Value) -> SysResult<Value> {
        let session_name = args
            .get("session")
            .and_then(Value::as_str)
            .ok_or_else(|| SysError::new(Errno::Einval, "session requise"))?;
        if session_name != MAIN_SESSION {
            return Err(SysError::new(
                Errno::Enotsup,
                format!("session non supportée en v1 : {session_name}"),
            ));
        }
        let provider_name = args
            .get("provider")
            .and_then(Value::as_str)
            .ok_or_else(|| SysError::new(Errno::Einval, "provider requis"))?;
        if provider_name != "mock" && provider_name != "openai_compat" {
            return Err(SysError::new(
                Errno::Enotsup,
                format!("provider non supporté : {provider_name}"),
            ));
        }
        let mut limits = AgentLimits::default();
        if let Some(l) = args.get("limits") {
            if !l.is_null() {
                limits
                    .apply_overrides(l)
                    .map_err(|m| SysError::new(Errno::Einval, m))?;
            }
        }
        let mut auto_approve: Vec<EffectClass> = Vec::new();
        if let Some(aa) = args.get("auto_approve") {
            if !aa.is_null() {
                let Some(arr) = aa.as_array() else {
                    return Err(SysError::new(
                        Errno::Einval,
                        "auto_approve doit être un tableau",
                    ));
                };
                for e in arr {
                    match e.as_str() {
                        Some("mutating") => auto_approve.push(EffectClass::Mutating),
                        Some("network") => auto_approve.push(EffectClass::Network),
                        Some("ui_control") => auto_approve.push(EffectClass::UiControl),
                        _ => {
                            return Err(SysError::new(
                                Errno::Einval,
                                "auto_approve : valeurs admises = mutating, network, ui_control",
                            ))
                        }
                    }
                }
            }
        }
        let base_url = args
            .get("base_url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let model = match args.get("model").and_then(Value::as_str) {
            Some(m) if !m.trim().is_empty() => m.trim().to_string(),
            _ => {
                if provider_name == "mock" {
                    "mock".to_string()
                } else {
                    "gpt-4o-mini".to_string()
                }
            }
        };
        // Clé API : en mémoire seulement (jamais VFS/snapshot/logs/événements).
        let api_key = args
            .get("api_key")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        let provider = self.build_provider(
            provider_name,
            &base_url,
            &model,
            &api_key,
            limits.timeout_llm_ms,
        );

        if let Some(s) = self.sessions.get_mut(session_name) {
            if s.state != AgentRunState::Idle || s.queued {
                return Err(SysError::new(
                    Errno::Ebusy,
                    "tour en cours : configuration refusée",
                ));
            }
            s.provider = provider;
            s.model = model.clone();
            s.api_key = api_key;
            s.auto_approve = auto_approve;
            s.limits = limits;
            let pid = s.pid;
            emit_agent(
                k,
                "agent.session.started",
                json!({ "session": session_name, "provider": provider_name, "model": model }),
            );
            return Ok(json!({ "ok": true, "pid": pid }));
        }

        // Première configuration : spawne la tâche `agent.session` avec ses capacités par défaut.
        let caps = [
            Capability::FsRead,
            Capability::FsWrite,
            Capability::TermExec,
            Capability::UiControl,
            Capability::NetLlm,
        ];
        let spawned = k.dispatch(
            SC::SPAWN,
            json!({ "kind": "agent.session", "name": "agent.main", "caps": caps }),
            Origin::Host,
        )?;
        let pid = spawned
            .get("pid")
            .and_then(Value::as_u64)
            .ok_or_else(|| SysError::new(Errno::Eio, "spawn sans pid"))? as Pid;
        let inbox = spawned
            .get("inbox")
            .and_then(Value::as_u64)
            .ok_or_else(|| SysError::new(Errno::Eio, "spawn sans inbox"))?
            as ChannelId;
        let s = Session {
            session: session_name.to_string(),
            pid,
            inbox,
            provider,
            model: model.clone(),
            api_key,
            auto_approve,
            limits,
            state: AgentRunState::Idle,
            queued: false,
            history: vec![ChatMessage::System {
                content: SYSTEM_PROMPT.to_string(),
            }],
            turn: 0,
            tool_calls: 0,
            bad_tool_calls: 0,
            consecutive_errors: 0,
            rate_retries_left: 1,
            assistant_text: String::new(),
            pending_calls: VecDeque::new(),
            llm_events: Vec::new(),
            llm_inflight: None,
            retry_at: None,
            needs_request: false,
            current: None,
            confirm: None,
            cancel_requested: false,
            rate_notify: VecDeque::new(),
            rate_open: VecDeque::new(),
            tool_call_seq: 0,
            audit_seq: 0,
            audit_seeded: false,
            usage_prompt: 0,
            usage_completion: 0,
        };
        self.sessions.insert(session_name.to_string(), s);
        emit_agent(
            k,
            "agent.session.started",
            json!({ "session": session_name, "provider": provider_name, "model": model }),
        );
        Ok(json!({ "ok": true, "pid": pid }))
    }

    fn send(&mut self, k: &mut Kernel, session: &str, text: &str) -> SysResult<Value> {
        if session != MAIN_SESSION {
            return Err(SysError::new(
                Errno::Enoent,
                format!("session inconnue : {session}"),
            ));
        }
        if text.len() > MAX_USER_TEXT_BYTES {
            return Err(SysError::new(Errno::E2big, "text > 8 Kio"));
        }
        let Some(s) = self.sessions.get(session) else {
            return Err(SysError::new(
                Errno::Enoent,
                format!("session inconnue : {session}"),
            ));
        };
        if s.state != AgentRunState::Idle || s.queued {
            return Err(SysError::new(Errno::Eagain, "un tour est déjà en cours"));
        }
        let (pid, inbox) = (s.pid, s.inbox);
        // §5.6 0x51 : dépose une enveloppe `agent.user_message` dans l'inbox de la tâche.
        k.dispatch(
            SC::CHANNEL_SEND,
            json!({
                "channel": inbox,
                "kind": "agent.user_message",
                "payload": { "text": text },
                "to": pid,
                "block": false
            }),
            Origin::Host,
        )?;
        if let Some(s) = self.sessions.get_mut(session) {
            s.queued = true;
        }
        Ok(json!({ "accepted": true }))
    }

    fn cancel(&mut self, _k: &mut Kernel, session: &str) -> SysResult<Value> {
        let Some(s) = self.sessions.get_mut(session) else {
            return Err(SysError::new(
                Errno::Enoent,
                format!("session inconnue : {session}"),
            ));
        };
        s.cancel_requested = true;
        Ok(json!({}))
    }

    fn confirm(&mut self, _k: &mut Kernel, call_id: u64, approved: bool) -> SysResult<Value> {
        let Some(s) = self.sessions.get_mut(self.session_key()) else {
            return Err(SysError::new(Errno::Enoent, "aucune session"));
        };
        let Some(c) = s.confirm.as_mut() else {
            return Err(SysError::new(
                Errno::Enoent,
                "aucun appel en attente de confirmation",
            ));
        };
        if c.call_id != call_id || c.response.is_some() {
            return Err(SysError::new(Errno::Enoent, "appel inconnu ou expiré"));
        }
        c.response = Some(approved);
        Ok(json!({}))
    }

    fn state(&mut self, _k: &mut Kernel, session: &str) -> SysResult<Value> {
        if session != MAIN_SESSION {
            return Err(SysError::new(
                Errno::Enoent,
                format!("session inconnue : {session}"),
            ));
        }
        let Some(s) = self.sessions.get(session) else {
            return Err(SysError::new(
                Errno::Enoent,
                format!("session inconnue : {session}"),
            ));
        };
        let state_str = if s.state == AgentRunState::Idle && s.queued {
            "thinking"
        } else {
            s.state.as_str()
        };
        let mut out = json!({ "state": state_str, "turn": s.turn });
        if let Some(a) = &s.current {
            out["pending"] = json!({
                "call_id": a.call_id,
                "tool": a.call.name,
                "args": a.args,
                "effect": effect_json(a.effect)
            });
        }
        Ok(out)
    }

    fn audit(
        &mut self,
        k: &mut Kernel,
        limit: Option<u32>,
        since_seq: Option<u64>,
    ) -> SysResult<Value> {
        Self::audit_entries(k, limit, since_seq)
    }

    fn on_tick(&mut self, k: &mut Kernel, pid: Pid) -> StepOutcome {
        let Some(key) = self
            .sessions
            .iter()
            .find(|(_, s)| s.pid == pid)
            .map(|(k, _)| k.clone())
        else {
            return StepOutcome::Exit(1);
        };
        let Some(mut s) = self.sessions.remove(&key) else {
            return StepOutcome::Exit(1);
        };
        let tools = &self.tools;
        let mut guard = 0;
        while guard < 128 {
            guard += 1;
            match step_session(&mut s, tools, k) {
                Step::Progress => continue,
                Step::Yield => break,
            }
        }
        self.sessions.insert(key, s);
        StepOutcome::Yield
    }

    fn on_hostcall_complete(&mut self, k: &mut Kernel, call_id: HostCallId, result: Value) {
        let Some(s) = self.sessions.values_mut().find(|s| {
            s.llm_inflight
                .as_ref()
                .is_some_and(|i| i.call_id == call_id)
        }) else {
            return;
        };
        let mut events: Vec<LlmEvent> = Vec::new();
        let res = s
            .provider
            .on_hostcall_result(k, call_id, &result, &mut |ev| events.push(ev));
        if let Err(code) = res {
            if !events.iter().any(|e| matches!(e, LlmEvent::Error { .. })) {
                events.push(LlmEvent::Error {
                    code,
                    message: "erreur provider".to_string(),
                });
            }
        }
        s.llm_events.extend(events);
        if !s.provider.is_pending() {
            s.llm_inflight = None;
        }
    }

    fn on_hostcall_progress(&mut self, k: &mut Kernel, call_id: HostCallId, chunk_b64: &str) {
        let Some(s) = self.sessions.values_mut().find(|s| {
            s.llm_inflight
                .as_ref()
                .is_some_and(|i| i.call_id == call_id)
        }) else {
            return;
        };
        let mut events: Vec<LlmEvent> = Vec::new();
        s.provider
            .on_progress(k, call_id, chunk_b64, &mut |ev| events.push(ev));
        s.llm_events.extend(events);
    }
}
