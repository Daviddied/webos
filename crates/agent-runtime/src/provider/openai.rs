//! Provider `openai_compat` (§5.9) : `POST {base_url}/chat/completions`,
//! en-têtes `Authorization: Bearer <api_key>` + `Content-Type: application/json`,
//! streaming SSE `stream: true`.
//!
//! La requête HTTP réelle est exécutée par l'hôte (`http.fetch`, §5.3) — ce
//! provider ne fabrique que le JSON et parse les octets SSE relayés par
//! `progress_hostcall` (`chunk_b64`) puis le corps final de `complete_hostcall`.
//! **La clé API n'apparaît dans aucun message, log, événement ni erreur.**

use std::fmt;

use base64::Engine;
use serde_json::{json, Value};
use sys_api::{Host, HostCallId, HostOp};

use crate::provider::LlmProvider;
use crate::types::{ChatMessage, LlmErrorCode, LlmEvent, LlmRequest, ToolCall, ToolSpec, Usage};

#[derive(Debug, Clone, Default)]
struct ToolAcc {
    id: String,
    name: String,
    args: String,
}

/// Provider OpenAI-compatible (streaming SSE).
pub struct OpenAiCompat {
    base_url: String,
    model: String,
    /// Clé API en mémoire seulement — jamais sérialisée ni loggée.
    api_key: String,
    timeout_ms: u64,
    pending: Option<HostCallId>,
    buf: Vec<u8>,
    content: String,
    tool_acc: Vec<ToolAcc>,
    usage: Usage,
    done_seen: bool,
    saw_data: bool,
    progress_seen: bool,
}

impl fmt::Debug for OpenAiCompat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenAiCompat")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &"<masquée>")
            .field("pending", &self.pending)
            .finish()
    }
}

impl OpenAiCompat {
    /// Construit un provider. `base_url` par défaut `https://api.openai.com/v1`.
    #[must_use]
    pub fn new(base_url: &str, model: &str, api_key: &str, timeout_ms: u64) -> Self {
        let base_url = if base_url.trim().is_empty() {
            "https://api.openai.com/v1".to_string()
        } else {
            base_url.trim().trim_end_matches('/').to_string()
        };
        let model = if model.trim().is_empty() {
            "gpt-4o-mini".to_string()
        } else {
            model.trim().to_string()
        };
        Self {
            base_url,
            model,
            api_key: api_key.to_string(),
            timeout_ms,
            pending: None,
            buf: Vec::new(),
            content: String::new(),
            tool_acc: Vec::new(),
            usage: Usage::default(),
            done_seen: false,
            saw_data: false,
            progress_seen: false,
        }
    }

    fn endpoint(&self) -> String {
        format!("{}/chat/completions", self.base_url)
    }

    fn reset_stream(&mut self) {
        self.pending = None;
        self.buf.clear();
        self.content.clear();
        self.tool_acc.clear();
        self.usage = Usage::default();
        self.done_seen = false;
        self.saw_data = false;
        self.progress_seen = false;
    }

    /// Construit le corps JSON `chat/completions` (sans la clé API).
    #[must_use]
    pub fn build_body(&self, req: &LlmRequest) -> Value {
        let model = if req.model.trim().is_empty() {
            self.model.clone()
        } else {
            req.model.clone()
        };
        let mut body = json!({
            "model": model,
            "messages": to_openai_messages(&req.messages),
            "stream": req.stream,
            "max_tokens": req.max_tokens
        });
        if !req.tools.is_empty() {
            body["tools"] = Value::Array(req.tools.iter().map(to_openai_tool).collect());
        }
        body
    }

    fn feed_bytes(&mut self, bytes: &[u8], on_event: &mut dyn FnMut(LlmEvent)) {
        self.buf.extend_from_slice(bytes);
        while let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line).trim().to_string();
            if line.is_empty() || line.starts_with(':') {
                continue;
            }
            let Some(data) = line.strip_prefix("data:") else {
                // `event:`, `id:`, `retry:` ignorés.
                continue;
            };
            let data = data.trim();
            if data.is_empty() {
                continue;
            }
            self.saw_data = true;
            if data == "[DONE]" {
                self.done_seen = true;
                continue;
            }
            self.handle_chunk_json(data, on_event);
        }
    }

    fn handle_chunk_json(&mut self, data: &str, on_event: &mut dyn FnMut(LlmEvent)) {
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return;
        };
        if let Some(err) = v.get("error") {
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("erreur de flux");
            on_event(LlmEvent::Error {
                code: LlmErrorCode::BadResponse,
                message: msg.to_string(),
            });
            return;
        }
        if let Some(u) = v.get("usage").and_then(Value::as_object) {
            if let Some(p) = u.get("prompt_tokens").and_then(Value::as_u64) {
                self.usage.prompt_tokens = p as u32;
            }
            if let Some(c) = u.get("completion_tokens").and_then(Value::as_u64) {
                self.usage.completion_tokens = c as u32;
            }
        }
        let Some(choice) = v
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
        else {
            return;
        };
        let delta = choice.get("delta").or_else(|| choice.get("message"));
        let Some(delta) = delta else { return };
        if let Some(text) = delta.get("content").and_then(Value::as_str) {
            if !text.is_empty() {
                self.content.push_str(text);
                on_event(LlmEvent::Delta(text.to_string()));
            }
        }
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for tc in calls {
                let idx = tc.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                while self.tool_acc.len() <= idx {
                    self.tool_acc.push(ToolAcc::default());
                }
                let acc = &mut self.tool_acc[idx];
                if let Some(id) = tc.get("id").and_then(Value::as_str) {
                    if !id.is_empty() {
                        acc.id = id.to_string();
                    }
                }
                if let Some(f) = tc.get("function") {
                    if let Some(name) = f.get("name").and_then(Value::as_str) {
                        if !name.is_empty() {
                            acc.name = name.to_string();
                        }
                    }
                    if let Some(args) = f.get("arguments").and_then(Value::as_str) {
                        acc.args.push_str(args);
                    }
                }
                // Format non-stream (message.tool_calls complet sans index).
                if let Some(id) = tc.get("id").and_then(Value::as_str) {
                    if acc.id.is_empty() {
                        acc.id = id.to_string();
                    }
                }
            }
        }
    }

    fn finish(&mut self, on_event: &mut dyn FnMut(LlmEvent)) {
        let calls: Vec<ToolCall> = self
            .tool_acc
            .iter()
            .enumerate()
            .filter(|(_, a)| !a.name.is_empty())
            .map(|(i, a)| ToolCall {
                id: if a.id.is_empty() {
                    format!("call_{i}")
                } else {
                    a.id.clone()
                },
                name: a.name.clone(),
                args_json: if a.args.trim().is_empty() {
                    "{}".to_string()
                } else {
                    a.args.clone()
                },
            })
            .collect();
        let mut usage = self.usage.clone();
        if usage.completion_tokens == 0 {
            let chars = self.content.chars().count()
                + calls.iter().map(|c| c.args_json.len()).sum::<usize>();
            usage.completion_tokens = chars.div_ceil(4) as u32;
        }
        if !calls.is_empty() {
            on_event(LlmEvent::ToolCalls(calls));
        }
        on_event(LlmEvent::Done { usage });
    }
}

fn to_openai_tool(spec: &ToolSpec) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": spec.name,
            "description": spec.description,
            "parameters": spec.parameters
        }
    })
}

/// Conversion `ChatMessage` (§5.9) → messages OpenAI.
#[must_use]
pub fn to_openai_messages(msgs: &[ChatMessage]) -> Vec<Value> {
    msgs.iter()
        .map(|m| match m {
            ChatMessage::System { content } => json!({ "role": "system", "content": content }),
            ChatMessage::User { content } => json!({ "role": "user", "content": content }),
            ChatMessage::Assistant {
                content,
                tool_calls,
            } => {
                let content_val = match content {
                    Some(c) => Value::String(c.clone()),
                    None => Value::Null,
                };
                let mut o = json!({ "role": "assistant", "content": content_val });
                if !tool_calls.is_empty() {
                    o["tool_calls"] = Value::Array(
                        tool_calls
                            .iter()
                            .map(|c| {
                                json!({
                                    "id": c.id,
                                    "type": "function",
                                    "function": { "name": c.name, "arguments": c.args_json }
                                })
                            })
                            .collect(),
                    );
                } else if content.is_none() {
                    o["content"] = json!("");
                }
                o
            }
            ChatMessage::Tool {
                call_id, content, ..
            } => {
                json!({ "role": "tool", "tool_call_id": call_id, "content": content })
            }
        })
        .collect()
}

impl LlmProvider for OpenAiCompat {
    fn id(&self) -> &'static str {
        "openai_compat"
    }

    fn complete(
        &mut self,
        host: &mut dyn Host,
        req: &LlmRequest,
        on_event: &mut dyn FnMut(LlmEvent),
    ) -> Result<(), LlmErrorCode> {
        self.reset_stream();
        if self.api_key.trim().is_empty() {
            let msg =
                "clé API absente : renseignez-la dans les réglages de l'assistant".to_string();
            on_event(LlmEvent::Error {
                code: LlmErrorCode::NotConfigured,
                message: msg,
            });
            return Err(LlmErrorCode::NotConfigured);
        }
        let body = self.build_body(req);
        let body_bytes = serde_json::to_vec(&body).unwrap_or_else(|_| b"{}".to_vec());
        let headers = json!({
            "Content-Type": "application/json",
            "Accept": "text/event-stream",
            "Authorization": format!("Bearer {}", self.api_key)
        });
        let args = json!({
            "url": self.endpoint(),
            "method": "POST",
            "headers": headers,
            "body_b64": base64::engine::general_purpose::STANDARD.encode(&body_bytes),
            "timeout_ms": self.timeout_ms,
            "stream": req.stream
        });
        let call_id = host.issue_hostcall(HostOp::HttpFetch, args);
        self.pending = Some(call_id);
        Ok(())
    }

    fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    fn pending_call(&self) -> Option<HostCallId> {
        self.pending
    }

    fn on_progress(
        &mut self,
        _host: &mut dyn Host,
        call_id: HostCallId,
        chunk_b64: &str,
        on_event: &mut dyn FnMut(LlmEvent),
    ) {
        if self.pending != Some(call_id) {
            return;
        }
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(chunk_b64) else {
            return;
        };
        self.progress_seen = true;
        self.feed_bytes(&bytes, on_event);
    }

    fn on_hostcall_result(
        &mut self,
        _host: &mut dyn Host,
        call_id: HostCallId,
        result: &Value,
        on_event: &mut dyn FnMut(LlmEvent),
    ) -> Result<(), LlmErrorCode> {
        if self.pending != Some(call_id) {
            return Ok(()); // réponse tardive après annulation : ignorée
        }
        self.pending = None;
        if let Some(err) = result.get("error") {
            let code = err.get("code").and_then(Value::as_str).unwrap_or("EIO");
            let msg = err.get("message").and_then(Value::as_str).unwrap_or("");
            let (lc, emsg) = match code {
                "ETIMEDOUT" => (
                    LlmErrorCode::Timeout,
                    format!("délai http.fetch dépassé ({msg})"),
                ),
                // §5.3 : EIO couvre réseau/CORS pour http.fetch → LLM_CORS (§5.9).
                "EIO" => (LlmErrorCode::Transport, format!("CORS: {msg}")),
                other => (LlmErrorCode::Transport, format!("{other}: {msg}")),
            };
            on_event(LlmEvent::Error {
                code: lc,
                message: emsg,
            });
            return Err(lc);
        }
        let status = result.get("status").and_then(Value::as_u64).unwrap_or(0);
        if status != 200 {
            let code = if status == 429 {
                LlmErrorCode::RateLimited
            } else {
                LlmErrorCode::HttpStatus
            };
            on_event(LlmEvent::Error {
                code,
                message: format!("HTTP {status}"),
            });
            return Err(code);
        }
        // Corps final : SSE relayé ou complétion JSON non-stream.
        // Si des chunks ont déjà été parsés via progress_hostcall, le corps final
        // est le flux complet déjà consommé : on ne le rejoue pas.
        if !self.progress_seen {
            if let Some(body_b64) = result.get("body_b64").and_then(Value::as_str) {
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(body_b64) {
                    self.consume_body(&bytes, on_event);
                }
            } else if let Some(body) = result.get("body").and_then(Value::as_str) {
                self.consume_body(body.as_bytes(), on_event);
            }
        }
        // Ligne résiduelle sans '\n' final.
        if !self.buf.is_empty() {
            let rest = std::mem::take(&mut self.buf);
            let line = String::from_utf8_lossy(&rest).trim().to_string();
            if let Some(data) = line.strip_prefix("data:").map(str::trim) {
                if data == "[DONE]" {
                    self.done_seen = true;
                } else if !data.is_empty() {
                    self.handle_chunk_json(data, on_event);
                }
            }
        }
        if self.tool_acc.is_empty() && self.content.is_empty() && !self.done_seen && !self.saw_data
        {
            let msg = "réponse LLM vide ou illisible".to_string();
            on_event(LlmEvent::Error {
                code: LlmErrorCode::BadResponse,
                message: msg,
            });
            return Err(LlmErrorCode::BadResponse);
        }
        self.finish(on_event);
        Ok(())
    }

    fn cancel(&mut self) {
        self.reset_stream();
    }
}

impl OpenAiCompat {
    fn consume_body(&mut self, bytes: &[u8], on_event: &mut dyn FnMut(LlmEvent)) {
        let text = String::from_utf8_lossy(bytes);
        let looks_sse = text.trim_start().starts_with("data:") || text.contains("\ndata:");
        if looks_sse {
            self.feed_bytes(bytes, on_event);
            return;
        }
        // Réponse non-stream : `{choices:[{message:{content, tool_calls}}], usage}`
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            if let Some(err) = v.get("error") {
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("erreur LLM");
                on_event(LlmEvent::Error {
                    code: LlmErrorCode::BadResponse,
                    message: msg.to_string(),
                });
                return;
            }
            if let Some(choice) = v
                .get("choices")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
            {
                if let Some(msg) = choice.get("message") {
                    if let Some(c) = msg.get("content").and_then(Value::as_str) {
                        if !c.is_empty() {
                            self.saw_data = true;
                            self.content.push_str(c);
                            on_event(LlmEvent::Delta(c.to_string()));
                        }
                    }
                    if let Some(calls) = msg.get("tool_calls").and_then(Value::as_array) {
                        self.saw_data = true;
                        for (i, tc) in calls.iter().enumerate() {
                            let id = tc
                                .get("id")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| format!("call_{i}"));
                            let (name, args) = match tc.get("function") {
                                Some(f) => (
                                    f.get("name")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string(),
                                    f.get("arguments")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string(),
                                ),
                                None => (String::new(), String::new()),
                            };
                            self.tool_acc.push(ToolAcc { id, name, args });
                        }
                    }
                }
            }
            if let Some(u) = v.get("usage").and_then(Value::as_object) {
                self.usage.prompt_tokens =
                    u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0) as u32;
                self.usage.completion_tokens = u
                    .get("completion_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as u32;
            }
        }
    }
}
