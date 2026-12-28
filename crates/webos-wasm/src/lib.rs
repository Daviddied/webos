//! `webos-wasm` — adaptateur ABI L0 (§5.2). **Seul** crate compilé en WASM.
//!
//! Expose les 9 exports contractuels (`abi_version`, `version`, `boot`, `tick`,
//! `syscall`, `poll_outbox`, `complete_hostcall`, `progress_hostcall`,
//! `snapshot`) par-dessus [`kernel::Kernel`]. Aucune logique propre ici
//! (§4.2) : l'adaptateur ne fait que du JSON ↔ types Rust et du pont d'état.
//!
//! État : un [`Kernel`] par instance WASM (mono-thread, §4.3), porté par un
//! `thread_local`. Les exports sont synchrones et **non-réentrants** (MUST 2,
//! §5.2) : l'hôte ne les rappelle pas depuis l'exécution d'un autre export.

use std::cell::RefCell;

use js_sys::Uint8Array;
use kernel::Kernel;
use wasm_bindgen::prelude::*;

thread_local! {
    /// Instance unique du noyau pour cette page/onglet. Non booté à la création.
    /// Le backend `agent-runtime` est enregistré dès la création → les syscalls
    /// `0x50`–`0x55` sont fonctionnels (§5.6, §5.8–5.9).
    static KERNEL: RefCell<Kernel> = RefCell::new({
        let mut k = Kernel::new();
        k.set_agent_backend(Box::new(agent_runtime::AgentRuntime::new()));
        k
    });
}

/// 1 — version d'ABI supportée (§5.2 `abi_version`).
#[wasm_bindgen]
#[must_use]
pub fn abi_version() -> u32 {
    sys_api::ABI_VERSION
}

/// semver du build (§5.2 `version`), ex. `"0.1.0"`.
#[wasm_bindgen]
#[must_use]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Initialise le noyau (§5.2 `boot`). `cfg_json` = BootConfig ; `snapshot` =
/// octets du slot choisi (`Uint8Array`) ou `null`. Retourne le BootReport JSON.
/// Un second appel retourne `{ ok:false, error:{ code:"ALREADY_BOOTED" } }` (MUST 1).
#[wasm_bindgen]
pub fn boot(cfg_json: &str, snapshot: JsValue) -> String {
    // `Uint8Array | null` : null/undefined → pas de snapshot (boot vierge).
    let snap: Option<Vec<u8>> = if snapshot.is_null() || snapshot.is_undefined() {
        None
    } else {
        Some(Uint8Array::new(&snapshot).to_vec())
    };
    KERNEL.with(|k| k.borrow_mut().boot(cfg_json, snap.as_deref()))
}

/// Avance le noyau d'un quantum d'ordonnancement (§5.2 `tick`). `now_ms` =
/// horloge murale (ms epoch). Synchrone, non-réentrant.
#[wasm_bindgen]
pub fn tick(now_ms: f64) {
    KERNEL.with(|k| k.borrow_mut().tick(now_ms as u64));
}

/// Appel système (§5.2 `syscall`). `nr` = numéro §5.6, `args_json` = objet JSON.
/// Retourne un SysReply JSON (`{ok:true,data}` | `{ok:false,err}`).
#[wasm_bindgen]
pub fn syscall(nr: u32, args_json: &str) -> String {
    KERNEL.with(|k| k.borrow_mut().syscall(nr, args_json))
}

/// Vide l'outbox dans l'ordre (§5.2 `poll_outbox`). Retourne HostEffect[] JSON.
#[wasm_bindgen]
pub fn poll_outbox() -> String {
    KERNEL.with(|k| k.borrow_mut().poll_outbox())
}

/// Termine un hostcall (§5.2 `complete_hostcall`). `result_json` = HostResult.
/// Invalide si `call_id` inconnu (ignoré, loggué côté noyau).
#[wasm_bindgen]
pub fn complete_hostcall(call_id: f64, result_json: &str) {
    KERNEL.with(|k| {
        k.borrow_mut()
            .complete_hostcall(call_id as u64, result_json)
    });
}

/// Progression d'un hostcall de streaming (§5.2 `progress_hostcall`).
/// `progress_json` = `{"chunk_b64":"<octets SSE bruts>"}`. Invalide hors streaming.
#[wasm_bindgen]
pub fn progress_hostcall(call_id: f64, progress_json: &str) {
    KERNEL.with(|k| {
        k.borrow_mut()
            .progress_hostcall(call_id as u64, progress_json)
    });
}

/// Sérialise l'état complet du noyau pour OPFS (§5.2 `snapshot`). ≤ 12 Mio en v1.
/// Retourne les octets bruts (en-tête `WOS1` + `abi` u32 LE + charge JSON CRC32).
#[wasm_bindgen]
#[must_use]
pub fn snapshot() -> Vec<u8> {
    KERNEL.with(|k| k.borrow_mut().snapshot())
}
