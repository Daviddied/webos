//! # agent-runtime — runtime d'agent webos (§5.8–5.9)
//!
//! Boucle plan → action → observation, historique de conversation, streaming,
//! 7 outils (§5.8.1), couche `LlmProvider` (`mock` déterministe + `openai_compat`
//! via `http.fetch`), confirmation humaine (120 s → refus), journal d'audit
//! (`/var/log/agent/audit.jsonl` via le canal d'audit du noyau), budgets.
//!
//! **Portable hors navigateur** : toute la logique se teste en natif avec
//! `kernel::Kernel` + `kernel::mock::MockHost`. Aucune dépendance `wasm-bindgen`.
//! En cas de divergence avec ARCHITECTURE.md §5, **§5 gagne**.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod provider;
pub mod runtime;
pub mod schema;
pub mod sha256;
pub mod tools;
pub mod types;

pub use provider::scripted::ScriptedTurn;
pub use provider::{LlmProvider, MockLlm, OpenAiCompat, ScriptedLlm};
pub use runtime::{
    truncate_context, AgentRuntime, MAIN_SESSION, SYSTEM_PROMPT, TRUNCATED_TOOL_MARKER,
};
pub use sha256::args_digest;
pub use tools::{Tool, ToolCtx, ToolRegistry};
pub use types::*;
