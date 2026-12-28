//! # sys-api — CONTRATS webos (ARCHITECTURE.md §5, normatif)
//!
//! Types, erreurs, numéros de syscall et traits partagés entre `kernel`,
//! `agent-runtime` et `webos-wasm`. **Ce crate ne dépend jamais de
//! `wasm-bindgen`** (§3.3) : toute la logique est testable en natif.
//!
//! En cas de divergence entre le code et ARCHITECTURE.md §5, **§5 gagne**.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod error;
pub mod sysnum;
pub mod traits;
pub mod types;

pub use error::{Errno, SysError, SysResult};
pub use sysnum::{SC, SYSCALL_COUNT};
pub use traits::{Host, SysApi};
pub use types::*;

/// Version d'ABI supportée (§5.0.1). Toute évolution additive reste en v1.
pub const ABI_VERSION: u32 = 1;

/// Limite de taille d'une requête syscall (§5.0.2).
pub const MAX_SYSCALL_REQUEST_BYTES: usize = 1_000_000;
/// Limite de taille d'un message IPC (§5.0.2).
pub const MAX_IPC_MESSAGE_BYTES: usize = 64 * 1024;
/// Limite de taille d'un payload d'événement (§5.0.2).
pub const MAX_EVENT_PAYLOAD_BYTES: usize = 16 * 1024;
/// Entrées max dans l'outbox avant overflow (§5.2 règle 3).
pub const OUTBOX_MAX_ENTRIES: usize = 512;
