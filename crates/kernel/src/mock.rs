//! `MockHost` — hôte factice pour `cargo test` natif (feature `mock-host`).
//!
//! Simule le navigateur côté hôte : tire l'outbox (`poll_outbox`), répond aux
//! hostcalls (`storage.*` en mémoire, `log.emit` collecté, `http.fetch`
//! stubé) via `complete_hostcall`, et expose un stockage persistant pour tester
//! le cycle écriture → sync → snapshot → restauration.

use std::collections::HashMap;

use serde_json::{json, Value};
use sys_api::HostEffect;

use crate::{base64_decode, base64_encode, Kernel};

/// Hôte factice.
#[derive(Debug, Default)]
pub struct MockHost {
    /// Stockage "OPFS" simulé : chemin logique → octets.
    pub storage: HashMap<String, Vec<u8>>,
    /// Journaux `log.emit` collectés (level, target, message).
    pub logs: Vec<(String, String, String)>,
    /// Réponses `http.fetch` stubées : url → corps.
    pub http: HashMap<String, Value>,
}

impl MockHost {
    /// Nouvel hôte vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Tire l'outbox et répond à chaque hostcall. Retourne le nombre de
    /// hostcalls traités. Les événements sont ignorés (le test lit l'outbox
    /// directement via [`Kernel::poll_outbox`]).
    pub fn drain(&mut self, k: &mut Kernel) -> usize {
        let outbox_json = k.poll_outbox();
        let effects: Vec<HostEffect> = serde_json::from_str(&outbox_json).unwrap_or_default();
        let mut handled = 0;
        for eff in effects {
            if eff.effect_type != "hostcall" {
                continue;
            }
            if let (Some(call_id), Some(op)) = (eff.call_id, eff.op.as_deref()) {
                let result = self.handle_hostcall(op, eff.args.unwrap_or(json!({})));
                let result_json = serde_json::to_string(&result).unwrap_or_else(|_| "{}".into());
                k.complete_hostcall(call_id, &result_json);
                handled += 1;
            }
        }
        handled
    }

    /// Traite un hostcall (op + args) et retourne le HostResult JSON.
    /// Public pour les harnais de test qui veulent intercaler
    /// `progress_hostcall` (streaming SSE) avant `complete_hostcall`.
    pub fn handle_hostcall(&mut self, op: &str, args: Value) -> Value {
        match op {
            "storage.write" => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("snapshot")
                    .to_string();
                let data = args
                    .get("data_b64")
                    .and_then(Value::as_str)
                    .and_then(base64_decode)
                    .unwrap_or_default();
                let bytes = data.len() as u64;
                self.storage.insert(path, data);
                json!({ "bytes": bytes })
            }
            "storage.read" => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("snapshot");
                match self.storage.get(path) {
                    Some(d) => json!({ "data_b64": base64_encode(d), "bytes": d.len() }),
                    None => json!({ "error": { "code": "ENOENT", "message": "introuvable" } }),
                }
            }
            "storage.delete" => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("snapshot");
                self.storage.remove(path);
                json!({})
            }
            "storage.list" => {
                let entries: Vec<Value> = self
                    .storage
                    .keys()
                    .map(|p| json!({ "path": p, "bytes": self.storage[p].len() as u64 }))
                    .collect();
                json!({ "entries": entries })
            }
            "log.emit" => {
                let level = args
                    .get("level")
                    .and_then(Value::as_str)
                    .unwrap_or("info")
                    .to_string();
                let target = args
                    .get("target")
                    .and_then(Value::as_str)
                    .unwrap_or("kernel")
                    .to_string();
                let message = args
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.logs.push((level, target, message));
                json!({})
            }
            "http.fetch" => {
                let url = args
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                match self.http.get(&url) {
                    // Stub chaîne → réponse §5.3 complète (`body_b64`).
                    Some(Value::String(s)) => json!({
                        "status": 200,
                        "headers": { "content-type": "text/event-stream" },
                        "body_b64": base64_encode(s.as_bytes())
                    }),
                    // Stub objet → renvoyé tel quel (permet de simuler 401/429/erreur EIO).
                    Some(other) => other.clone(),
                    None => json!({ "error": { "code": "EIO", "message": "stub absent" } }),
                }
            }
            other => {
                json!({ "error": { "code": "ENOTSUP", "message": format!("hostcall inconnu: {other}") } })
            }
        }
    }

    /// Avance de `ticks` ticks en drainant l'outbox à chaque image.
    pub fn run(&mut self, k: &mut Kernel, ticks: u64, start_ms: u64) {
        let mut now = start_ms;
        for _ in 0..ticks {
            now = now.saturating_add(16); // ~60 Hz
            k.tick(now);
            self.drain(k);
        }
    }
}
