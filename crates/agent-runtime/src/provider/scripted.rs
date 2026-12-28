//! Provider `scripted` — file de tours pré-programmés, sans réseau. Utilisé
//! par les tests du runtime pour exercer les 7 outils, les erreurs et les
//! budgets de façon déterministe (le provider `mock` reste le script normatif
//! §5.9 de la démo/CI).

use std::collections::VecDeque;

use sys_api::Host;

use crate::provider::LlmProvider;
use crate::types::{LlmErrorCode, LlmEvent, LlmRequest, ToolCall, Usage};

/// Un tour scénarisé : deltas texte, appels d'outils, erreur éventuelle.
#[derive(Debug, Clone, Default)]
pub struct ScriptedTurn {
    /// Fragments de texte émis.
    pub deltas: Vec<String>,
    /// Appels d'outils émis.
    pub tool_calls: Vec<ToolCall>,
    /// Erreur émise à la place de `Done`.
    pub error: Option<(LlmErrorCode, String)>,
    /// Usage rapporté.
    pub usage: Usage,
}

impl ScriptedTurn {
    /// Tour « réponse finale » avec un texte.
    #[must_use]
    pub fn text(text: &str) -> Self {
        Self {
            deltas: vec![text.to_string()],
            ..Default::default()
        }
    }
    /// Tour « appel d'outils ».
    #[must_use]
    pub fn calls(calls: Vec<ToolCall>) -> Self {
        Self {
            tool_calls: calls,
            ..Default::default()
        }
    }
    /// Tour « erreur ».
    #[must_use]
    pub fn error(code: LlmErrorCode, message: &str) -> Self {
        Self {
            error: Some((code, message.to_string())),
            ..Default::default()
        }
    }
}

/// Provider scénarisé : consomme un tour par appel `complete`.
#[derive(Debug, Default)]
pub struct ScriptedLlm {
    turns: VecDeque<ScriptedTurn>,
}

impl ScriptedLlm {
    /// Construit depuis une liste de tours (consommés dans l'ordre).
    #[must_use]
    pub fn new(turns: Vec<ScriptedTurn>) -> Self {
        Self {
            turns: turns.into(),
        }
    }
}

impl LlmProvider for ScriptedLlm {
    fn id(&self) -> &'static str {
        "mock"
    }

    fn complete(
        &mut self,
        _host: &mut dyn Host,
        _req: &LlmRequest,
        on_event: &mut dyn FnMut(LlmEvent),
    ) -> Result<(), LlmErrorCode> {
        let turn = self
            .turns
            .pop_front()
            .unwrap_or_else(|| ScriptedTurn::text("(script épuisé)"));
        if let Some((code, message)) = turn.error {
            on_event(LlmEvent::Error { code, message });
            return Err(code);
        }
        for d in turn.deltas {
            on_event(LlmEvent::Delta(d));
        }
        if !turn.tool_calls.is_empty() {
            on_event(LlmEvent::ToolCalls(turn.tool_calls));
        }
        on_event(LlmEvent::Done { usage: turn.usage });
        Ok(())
    }
}
