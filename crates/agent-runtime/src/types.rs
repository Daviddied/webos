//! Types du contrat agent-runtime (§5.8–5.9) : messages LLM, outils, audit,
//! budgets, états. Sérialisation JSON `snake_case` (§5.0.2).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sys_api::EffectClass;

// ---- §5.8 : outils ----

/// Erreur d'outil (`ToolResult.error`), codes stables §5.8.2.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolError {
    /// `TOOL_NOT_FOUND` | `TOOL_BAD_ARGS` | `TOOL_DENIED` | `TOOL_TIMEOUT` |
    /// `TOOL_FAILED` | `TOOL_CANCELLED`.
    pub code: String,
    /// Message lisible (pour `TOOL_FAILED` : préfixé du nom d'Errno noyau).
    pub message: String,
}

/// Résultat d'un outil (§5.8).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolResult {
    /// Succès.
    pub ok: bool,
    /// Texte renvoyé au LLM (≤ 64 Kio, tronqué avec marqueur).
    pub content: String,
    /// Erreur stable, si `!ok`.
    pub error: Option<ToolError>,
    /// `content` a été tronqué.
    pub output_truncated: bool,
    /// Résumé non sensible whitelisté pour l'audit (§5.8.4).
    pub audit: Value,
}

impl ToolResult {
    /// Succès : `content` = JSON sérialisé de `payload`.
    #[must_use]
    pub fn ok(payload: &Value, audit: Value) -> Self {
        Self {
            ok: true,
            content: serde_json::to_string(payload).unwrap_or_else(|_| "{}".into()),
            error: None,
            output_truncated: false,
            audit,
        }
    }

    /// Succès avec texte brut (déjà tronqué le cas échéant).
    #[must_use]
    pub fn ok_text(content: String, truncated: bool, audit: Value) -> Self {
        Self {
            ok: true,
            content,
            error: None,
            output_truncated: truncated,
            audit,
        }
    }

    /// Échec avec code stable §5.8.2.
    #[must_use]
    pub fn err(code: &str, message: impl Into<String>, audit: Value) -> Self {
        let message = message.into();
        let payload = serde_json::json!({
            "ok": false,
            "error": { "code": code, "message": message }
        });
        Self {
            ok: false,
            content: payload.to_string(),
            error: Some(ToolError {
                code: code.to_string(),
                message,
            }),
            output_truncated: false,
            audit,
        }
    }
}

// ---- §5.9 : contrat LLM ----

/// Requête LLM (§5.9).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmRequest {
    /// Modèle demandé.
    pub model: String,
    /// Historique de conversation.
    pub messages: Vec<ChatMessage>,
    /// Outils exposés.
    pub tools: Vec<ToolSpec>,
    /// Budget de sortie.
    pub max_tokens: u32,
    /// Streaming SSE demandé.
    pub stream: bool,
}

/// Message de conversation (§5.9), étiqueté par `role`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum ChatMessage {
    /// Message système (jamais tronqué).
    System {
        /// Contenu.
        content: String,
    },
    /// Message utilisateur.
    User {
        /// Contenu.
        content: String,
    },
    /// Message assistant (texte et/ou appels d'outils).
    Assistant {
        /// Texte éventuel.
        content: Option<String>,
        /// Appels d'outils demandés.
        #[serde(default)]
        tool_calls: Vec<ToolCall>,
    },
    /// Résultat d'outil renvoyé au modèle.
    Tool {
        /// Identifiant de l'appel (corrélation).
        call_id: String,
        /// Nom de l'outil.
        name: String,
        /// Contenu (JSON ou texte d'erreur).
        content: String,
    },
}

/// Appel d'outil émis par le modèle.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolCall {
    /// Identifiant fourni par le modèle.
    pub id: String,
    /// Nom de l'outil (`fs.read`, …).
    pub name: String,
    /// Arguments bruts (chaîne JSON).
    pub args_json: String,
}

/// Spécification d'outil exposée au LLM.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    /// Nom.
    pub name: String,
    /// Description.
    pub description: String,
    /// JSON Schema des arguments.
    pub parameters: Value,
}

/// Consommation de tokens rapportée par le provider.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct Usage {
    /// Tokens d'entrée.
    pub prompt_tokens: u32,
    /// Tokens de sortie.
    pub completion_tokens: u32,
}

/// Événements produits par un provider pendant `complete`.
#[derive(Debug, Clone)]
pub enum LlmEvent {
    /// Fragment de texte (streaming).
    Delta(String),
    /// Appels d'outils complets.
    ToolCalls(Vec<ToolCall>),
    /// Fin de réponse.
    Done {
        /// Usage éventuel.
        usage: Usage,
    },
    /// Erreur.
    Error {
        /// Code stable.
        code: LlmErrorCode,
        /// Message (désinfecté, jamais de clé).
        message: String,
    },
}

/// Erreurs LLM (§5.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmErrorCode {
    /// Échec transport / réseau.
    Transport,
    /// Statut HTTP non-200.
    HttpStatus,
    /// HTTP 429.
    RateLimited,
    /// Réponse illisible.
    BadResponse,
    /// Délai dépassé.
    Timeout,
    /// Annulé.
    Cancelled,
    /// Provider non configuré (clé absente).
    NotConfigured,
}

impl LlmErrorCode {
    /// Mapping vers `agent.error.code` (§5.9). `HttpStatus` extrait le code
    /// HTTP du message (`HTTP 401` → `LLM_HTTP_401`).
    #[must_use]
    pub fn agent_code(self, message: &str) -> String {
        match self {
            LlmErrorCode::Transport => {
                if message.starts_with("CORS") {
                    "LLM_CORS".to_string()
                } else {
                    "LLM_TRANSPORT".to_string()
                }
            }
            LlmErrorCode::HttpStatus => {
                let status: String = message
                    .chars()
                    .skip_while(|c| !c.is_ascii_digit())
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if status.is_empty() {
                    "LLM_BAD_RESPONSE".to_string()
                } else {
                    format!("LLM_HTTP_{status}")
                }
            }
            LlmErrorCode::RateLimited => "LLM_RATE_LIMITED".to_string(),
            LlmErrorCode::BadResponse => "LLM_BAD_RESPONSE".to_string(),
            LlmErrorCode::Timeout => "LLM_TIMEOUT".to_string(),
            LlmErrorCode::Cancelled => "LLM_CANCELLED".to_string(),
            LlmErrorCode::NotConfigured => "LLM_NOT_CONFIGURED".to_string(),
        }
    }
}

// ---- §5.8.4 : audit ----

/// Décision de confirmation (§5.8.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditDecision {
    /// Exécution sans confirmation (ReadOnly, UiControl, auto_approve).
    Auto,
    /// Confirmée par l'utilisateur.
    Confirmed,
    /// Refusée par l'utilisateur.
    Denied,
    /// Refus automatique après timeout (120 s).
    Timeout,
    /// Échec (validation, outil, budget…).
    Error,
}

impl AuditDecision {
    /// Valeur JSON.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            AuditDecision::Auto => "auto",
            AuditDecision::Confirmed => "confirmed",
            AuditDecision::Denied => "denied",
            AuditDecision::Timeout => "timeout",
            AuditDecision::Error => "error",
        }
    }
}

/// Entrée du journal d'audit (§5.8.4). Aucune valeur d'argument : seulement
/// `args_digest` + `summary` whitelisté.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AuditEntry {
    /// Séquence monotone.
    pub seq: u64,
    /// Horloge murale (ms epoch).
    pub ts_ms: u64,
    /// Session (`"main"`).
    pub session: String,
    /// Tour LLM courant (1-based).
    pub turn: u32,
    /// Outil.
    pub tool: String,
    /// `sha256:<hex>` du JSON canonique des arguments.
    pub args_digest: String,
    /// Classe d'effet (`read_only` | `mutating` | `network` | `ui_control`).
    pub effect: String,
    /// `auto` | `confirmed` | `denied` | `timeout` | `error`.
    pub decision: String,
    /// Succès de l'outil.
    pub ok: bool,
    /// Durée (ms, horloge uptime).
    pub duration_ms: u32,
    /// Erreur éventuelle (code stable).
    pub error: Option<String>,
    /// Résumé non sensible whitelisté (`path`, `bytes`, `app`, `exit_code`, `command[:80]`).
    pub summary: Value,
}

// ---- §5.9 : budgets et états ----

/// Budgets d'une session (§5.9, §5.6 0x50). Défauts normatifs :
/// `max_turns=12`, `max_tool_calls=24`, `max_context_tokens=32000`,
/// `max_output_tokens=2048`, `timeout_llm_ms=30000`, `timeout_tool_ms=2000`,
/// `max_consecutive_errors=3`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentLimits {
    /// Itérations LLM max par tour utilisateur.
    pub max_turns: u32,
    /// Appels d'outils max par tour utilisateur.
    pub max_tool_calls: u32,
    /// Budget de contexte en tokens (estimation caractères / 4).
    pub max_context_tokens: u32,
    /// Tokens de sortie max.
    pub max_output_tokens: u32,
    /// Délai LLM max (ms).
    pub timeout_llm_ms: u64,
    /// Délai d'exécution d'un outil (ms).
    pub timeout_tool_ms: u64,
    /// Erreurs consécutives avant arrêt.
    pub max_consecutive_errors: u32,
}

impl Default for AgentLimits {
    fn default() -> Self {
        Self {
            max_turns: 12,
            max_tool_calls: 24,
            max_context_tokens: 32_000,
            max_output_tokens: 2_048,
            timeout_llm_ms: 30_000,
            timeout_tool_ms: 2_000,
            max_consecutive_errors: 3,
        }
    }
}

impl AgentLimits {
    /// Applique des surcharges partielles (`agent_configure.limits`).
    /// Bornes de validation : hors bornes → `Err(message)` (`EINVAL`).
    pub fn apply_overrides(&mut self, v: &Value) -> Result<(), String> {
        let Some(obj) = v.as_object() else {
            return Err("limits doit être un objet".into());
        };
        let get_u64 = |key: &str, min: u64, max: u64| -> Result<Option<u64>, String> {
            match obj.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(x) => match x.as_u64() {
                    Some(n) if (min..=max).contains(&n) => Ok(Some(n)),
                    _ => Err(format!(
                        "limits.{key} doit être un entier dans {min}..={max}"
                    )),
                },
            }
        };
        if let Some(n) = get_u64("max_turns", 1, 64)? {
            self.max_turns = n as u32;
        }
        if let Some(n) = get_u64("max_tool_calls", 1, 128)? {
            self.max_tool_calls = n as u32;
        }
        if let Some(n) = get_u64("max_context_tokens", 256, 1_000_000)? {
            self.max_context_tokens = n as u32;
        }
        if let Some(n) = get_u64("max_output_tokens", 1, 32_768)? {
            self.max_output_tokens = n as u32;
        }
        if let Some(n) = get_u64("timeout_llm_ms", 100, 600_000)? {
            self.timeout_llm_ms = n;
        }
        if let Some(n) = get_u64("timeout_tool_ms", 100, 60_000)? {
            self.timeout_tool_ms = n;
        }
        if let Some(n) = get_u64("max_consecutive_errors", 1, 10)? {
            self.max_consecutive_errors = n as u32;
        }
        Ok(())
    }
}

/// État exposé par `agent_state` (§5.6 0x54).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentRunState {
    /// Aucun tour en cours.
    Idle,
    /// Appel LLM en cours.
    Thinking,
    /// Appels d'outils en attente d'exécution.
    ToolPending,
    /// Confirmation humaine attendue.
    AwaitingConfirm,
    /// Outil en cours d'exécution (transitoire dans un tick).
    RunningTool,
}

impl AgentRunState {
    /// Valeur JSON (`idle`, `thinking`, `tool_pending`, `awaiting_confirm`, `running_tool`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            AgentRunState::Idle => "idle",
            AgentRunState::Thinking => "thinking",
            AgentRunState::ToolPending => "tool_pending",
            AgentRunState::AwaitingConfirm => "awaiting_confirm",
            AgentRunState::RunningTool => "running_tool",
        }
    }
}

/// Estimation tokens d'un historique (§5.9 : caractères / 4).
#[must_use]
pub fn estimate_tokens(messages: &[ChatMessage]) -> u32 {
    let chars: usize = messages
        .iter()
        .map(|m| match m {
            ChatMessage::System { content } | ChatMessage::User { content } => {
                content.chars().count()
            }
            ChatMessage::Assistant {
                content,
                tool_calls,
            } => {
                content.as_deref().map_or(0, |c| c.chars().count())
                    + tool_calls
                        .iter()
                        .map(|c| c.name.chars().count() + c.args_json.chars().count())
                        .sum::<usize>()
            }
            ChatMessage::Tool { content, .. } => content.chars().count(),
        })
        .sum();
    chars.div_ceil(4) as u32
}

/// Valeur JSON de `EffectClass` (`"read_only"`, …).
#[must_use]
pub fn effect_json(e: EffectClass) -> &'static str {
    match e {
        EffectClass::ReadOnly => "read_only",
        EffectClass::Mutating => "mutating",
        EffectClass::Network => "network",
        EffectClass::UiControl => "ui_control",
    }
}

/// Vérifie le timeout d'un outil (§5.8.2 : > `timeout_tool_ms`).
#[must_use]
pub fn tool_timed_out(elapsed_ms: u64, limit_ms: u64) -> bool {
    elapsed_ms > limit_ms
}
