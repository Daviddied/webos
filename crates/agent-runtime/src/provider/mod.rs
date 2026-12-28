//! Couche abstraite `LlmProvider` (§5.9) + providers `mock` et
//! `openai_compat`. Le runtime ne connaît que ce trait.

pub mod mock;
pub mod openai;
pub mod scripted;

use serde_json::Value;
use sys_api::{Host, HostCallId};

use crate::types::{LlmErrorCode, LlmEvent, LlmRequest};

pub use mock::MockLlm;
pub use openai::OpenAiCompat;
pub use scripted::ScriptedLlm;

/// Fournisseur LLM (§5.9).
///
/// `complete` est synchrone pour un provider local (mock/scripted). Un provider
/// réseau (`openai_compat`) émet un hostcall `http.fetch` via `host` et laisse
/// `is_pending()` vrai ; les octets SSE arrivent ensuite par `on_progress` et
/// la fin par `on_hostcall_result` (appelés par le runtime quand le noyau
/// livre `progress_hostcall` / `complete_hostcall`).
pub trait LlmProvider {
    /// `"mock"` | `"openai_compat"`.
    fn id(&self) -> &'static str;

    /// Lance une complétion. Les événements sont poussés dans `on_event`.
    fn complete(
        &mut self,
        host: &mut dyn Host,
        req: &LlmRequest,
        on_event: &mut dyn FnMut(LlmEvent),
    ) -> Result<(), LlmErrorCode>;

    // ---- extensions streaming / hostcall asynchrone ----

    /// Un hostcall est-il en attente de réponse ?
    fn is_pending(&self) -> bool {
        false
    }

    /// Identifiant du hostcall en attente.
    fn pending_call(&self) -> Option<HostCallId> {
        None
    }

    /// Octets SSE bruts reçus (`{"chunk_b64": …}` déjà décodé en base64 côté runtime).
    fn on_progress(
        &mut self,
        _host: &mut dyn Host,
        _call_id: HostCallId,
        _chunk_b64: &str,
        _on_event: &mut dyn FnMut(LlmEvent),
    ) {
    }

    /// Résultat final du hostcall `http.fetch` (`{status, headers, body_b64}` ou `{error:{code,message}}`).
    fn on_hostcall_result(
        &mut self,
        _host: &mut dyn Host,
        _call_id: HostCallId,
        _result: &Value,
        _on_event: &mut dyn FnMut(LlmEvent),
    ) -> Result<(), LlmErrorCode> {
        Ok(())
    }

    /// Annule la requête en cours (libère l'état, ignore les réponses tardives).
    fn cancel(&mut self) {}
}
