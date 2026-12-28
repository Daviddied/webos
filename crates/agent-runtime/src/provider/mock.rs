//! Provider `mock` (§5.9) — script déterministe, zéro réseau. Seule
//! dépendance des tests CI et de la démo hors-ligne.
//!
//! Script au tour 1 (dernier message = `User`) :
//! - si le texte contient « crée »/« créer »/« cree » **et** un nom de fichier
//!   `([\w./-]+\.md)`, le provider émet `ToolCalls [fs.write { path:
//!   "/home/user/<nom>", content: "# <nom>\n\n<détail>\n", mode: "overwrite" }]` ;
//! - sinon si le texte contient « résume »/« résumé »/« summarize » et un nom
//!   de fichier `.md`, il émet `ToolCalls [fs.read { path: "/home/user/<nom>" }]`
//!   (lecture seule, pas de confirmation) ;
//! - sinon il répond un texte fixe sans outil.
//!
//! Au tour suivant (dernier message = `Tool`), il répond un résumé final des
//! résultats d'outils (`Done`, aucun `ToolCall`) — pour `fs.read`, la première
//! ligne non vide + compteurs lignes/octets.

use sys_api::Host;

use crate::provider::LlmProvider;
use crate::types::{
    estimate_tokens, ChatMessage, LlmErrorCode, LlmEvent, LlmRequest, ToolCall, Usage,
};

/// Provider mock déterministe.
#[derive(Debug, Default, Clone)]
pub struct MockLlm;

impl MockLlm {
    /// Nouveau provider mock.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

/// Texte fixe quand la demande ne déclenche pas le script d'outil.
pub const MOCK_FIXED_REPLY: &str =
    "Mode mock — aucun outil déclenché. Essayez : « crée un fichier notes.md avec un plan de projet ».";

/// Extrait le premier nom de fichier `.md` d'un texte (équivalent de la regex
/// `([\w./-]+\.md)` sans dépendance `regex`).
#[must_use]
pub fn find_md_filename(text: &str) -> Option<String> {
    let mut cur = String::new();
    let mut found: Vec<String> = Vec::new();
    let flush = |cur: &mut String, found: &mut Vec<String>| {
        if cur.len() > 3 && cur.ends_with(".md") {
            found.push(std::mem::take(cur));
        } else {
            cur.clear();
        }
    };
    for ch in text.chars() {
        if ch.is_alphanumeric() || matches!(ch, '_' | '.' | '-' | '/') {
            cur.push(ch);
        } else {
            flush(&mut cur, &mut found);
        }
    }
    flush(&mut cur, &mut found);
    found.into_iter().next()
}

fn has_create_word(lower: &str) -> bool {
    ["crée", "cree", "créer", "creer", "créez", "creez"]
        .iter()
        .any(|w| lower.contains(w))
}

fn has_summarize_word(lower: &str) -> bool {
    [
        "résume",
        "resume",
        "résumé",
        "resumer",
        "summarize",
        "summarise",
        "synthèse",
        "synthese",
        "explique-moi le contenu",
    ]
    .iter()
    .any(|w| lower.contains(w))
}

/// Résume déterministe du contenu d'un fichier lu par `fs.read` (mode mock) :
/// première ligne non vide + nombre de lignes + nombre d'octets.
fn summarize_content(content: &str) -> String {
    let lines: Vec<&str> = content.lines().filter(|l| !l.trim().is_empty()).collect();
    let first = lines.first().map(|l| l.trim()).unwrap_or("(vide)");
    format!(
        "{} — {} ligne(s) non vide(s), {} octet(s).",
        first,
        lines.len(),
        content.len()
    )
}

fn extract_detail(user_text: &str) -> String {
    let lower = user_text.to_lowercase();
    for marker in [" avec ", " contenant ", " with "] {
        if let Some(pos) = lower.find(marker) {
            let start = pos + marker.len();
            let detail = user_text[start..].trim();
            if !detail.is_empty() {
                return detail.to_string();
            }
        }
    }
    user_text.trim().to_string()
}

/// Construit la réponse scriptée d'un tour (texte + éventuel appel d'outil).
fn script_for(req: &LlmRequest) -> (String, Vec<ToolCall>) {
    match req.messages.last() {
        Some(ChatMessage::User { content }) => {
            let lower = content.to_lowercase();
            if has_create_word(&lower) {
                if let Some(name) = find_md_filename(content) {
                    let path = if name.starts_with('/') {
                        name.clone()
                    } else {
                        format!("/home/user/{}", name.trim_start_matches("./"))
                    };
                    let detail = extract_detail(content);
                    let file_content = format!("# {name}\n\n{detail}\n");
                    let args = serde_json::json!({
                        "path": path,
                        "content": file_content,
                        "mode": "overwrite"
                    });
                    let text = format!("Je vais créer le fichier {path}.");
                    let call = ToolCall {
                        id: "mock_call_1".to_string(),
                        name: "fs.write".to_string(),
                        args_json: args.to_string(),
                    };
                    return (text, vec![call]);
                }
            }
            if has_summarize_word(&lower) {
                if let Some(name) = find_md_filename(content) {
                    let path = if name.starts_with('/') {
                        name.clone()
                    } else {
                        format!("/home/user/{}", name.trim_start_matches("./"))
                    };
                    let args = serde_json::json!({ "path": path });
                    let text = format!("Je lis {path} pour le résumer.");
                    let call = ToolCall {
                        id: "mock_call_1".to_string(),
                        name: "fs.read".to_string(),
                        args_json: args.to_string(),
                    };
                    return (text, vec![call]);
                }
            }
            (MOCK_FIXED_REPLY.to_string(), vec![])
        }
        Some(ChatMessage::Tool { .. }) => {
            // Résumé final des résultats d'outils (dernier bloc Tool).
            let mut parts: Vec<String> = Vec::new();
            let mut summaries: Vec<String> = Vec::new();
            for m in req.messages.iter().rev() {
                if let ChatMessage::Tool { name, content, .. } = m {
                    let parsed: serde_json::Value =
                        serde_json::from_str(content).unwrap_or(serde_json::Value::Null);
                    let ok = parsed
                        .get("ok")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false);
                    if ok {
                        if name == "fs.read" {
                            if let Some(text) =
                                parsed.get("content").and_then(serde_json::Value::as_str)
                            {
                                summaries.push(summarize_content(text));
                                continue;
                            }
                        }
                        if let Some(path) = parsed.get("path").and_then(serde_json::Value::as_str) {
                            let bytes = parsed
                                .get("bytes_written")
                                .or_else(|| parsed.get("bytes"))
                                .and_then(serde_json::Value::as_u64)
                                .unwrap_or(0);
                            parts.push(format!("{name} : {path} ({bytes} octets)"));
                        } else {
                            parts.push(format!("{name} : ok"));
                        }
                    } else {
                        let code = parsed
                            .get("error")
                            .and_then(|e| e.get("code"))
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("échec");
                        parts.push(format!("{name} : échec ({code})"));
                    }
                } else {
                    break;
                }
            }
            if !summaries.is_empty() {
                (format!("Résumé : {}", summaries.join(" ; ")), vec![])
            } else if parts.is_empty() {
                ("Terminé.".to_string(), vec![])
            } else {
                (format!("C'est fait — {}.", parts.join(" ; ")), vec![])
            }
        }
        _ => (MOCK_FIXED_REPLY.to_string(), vec![]),
    }
}

impl LlmProvider for MockLlm {
    fn id(&self) -> &'static str {
        "mock"
    }

    fn complete(
        &mut self,
        _host: &mut dyn Host,
        req: &LlmRequest,
        on_event: &mut dyn FnMut(LlmEvent),
    ) -> Result<(), LlmErrorCode> {
        let (text, calls) = script_for(req);
        let prompt_chars: usize = req
            .messages
            .iter()
            .map(|m| match m {
                ChatMessage::System { content } | ChatMessage::User { content } => content.len(),
                ChatMessage::Assistant {
                    content,
                    tool_calls,
                } => {
                    content.as_deref().map_or(0, str::len)
                        + tool_calls
                            .iter()
                            .map(|c| c.name.len() + c.args_json.len())
                            .sum::<usize>()
                }
                ChatMessage::Tool { content, .. } => content.len(),
            })
            .sum();
        let usage = Usage {
            prompt_tokens: (prompt_chars / 4) as u32,
            completion_tokens: (text.len() / 4 + calls.len() * 16) as u32,
        };
        // Streaming simulé : deux deltas pour le texte, puis ToolCalls/Done.
        if !text.is_empty() {
            let split = text.len() / 2;
            let (a, b) = match text.char_indices().nth(split) {
                Some((idx, _)) => text.split_at(idx),
                None => (text.as_str(), ""),
            };
            on_event(LlmEvent::Delta(a.to_string()));
            if !b.is_empty() {
                on_event(LlmEvent::Delta(b.to_string()));
            }
        }
        if !calls.is_empty() {
            on_event(LlmEvent::ToolCalls(calls));
        }
        on_event(LlmEvent::Done { usage });
        let _ = estimate_tokens(&req.messages);
        Ok(())
    }
}
