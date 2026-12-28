//! Helpers de réponse syscall (SysReply JSON, §5.2).

use serde_json::{json, Value};
use sys_api::SysError;

/// Réponse succès : `{ok:true, data}`.
#[must_use]
pub fn ok(data: Value) -> String {
    json!({ "ok": true, "data": data }).to_string()
}

/// Réponse succès vide : `{ok:true, data:{}}`.
#[must_use]
pub fn ok_empty() -> String {
    ok(json!({}))
}

/// Réponse erreur : `{ok:false, err:{code, name, message}}`.
#[must_use]
pub fn err(e: &SysError) -> String {
    json!({
        "ok": false,
        "err": { "code": e.code.code(), "name": e.code.name(), "message": e.message }
    })
    .to_string()
}

/// Construit une `SysError` depuis un code + message formaté.
#[must_use]
pub fn syserr(code: sys_api::Errno, msg: impl std::fmt::Display) -> SysError {
    SysError::new(code, msg.to_string())
}
