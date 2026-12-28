//! Persistance (§5.7.5) : snapshot binaire `WOS1` + charge JSON protégée par
//! CRC32, et write-behind piloté par la tâche `fs.autosync` (débounce 500 ms,
//! au plus 1 `storage.write` en vol). Le noyau n'écrit **jamais** le stockage
//! directement : il émet un hostcall `storage.write { path:"snapshot" }`.

use std::collections::BTreeSet;

use serde_json::{json, Map, Value};
use sys_api::{HostOp, Pid};

use crate::scheduler::{BlockReason, StepOutcome};
use crate::vfs::{parent_dir, DirNode, FileNode, MODE_DIR};
use crate::{Kernel, Vfs};

/// Débounce write-behind (ms, §5.7.5).
pub const DEBOUNCE_MS: u64 = 500;

/// Reasons d'échec de restauration (§5.2 BootWarning).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// CRC32 invalide.
    Checksum,
    /// ABI du snapshot incompatible.
    Abi,
    /// Charge malformée.
    Malformed,
}

/// Le chemin est-il sous `/tmp` (non persisté, §5.7.2) ?
fn under_tmp(path: &str) -> bool {
    path == "/tmp" || path.starts_with("/tmp/")
}

/// Sérialise l'état VFS en snapshot binaire (§5.7.5).
///
/// Layout : `"WOS1"` (4 o) + `abi` u32 LE + charge JSON UTF-8. La charge porte
/// `generation`, `nodes` (fichiers, hors `/tmp`), `dirs`, et `crc32` (CRC32 de
/// la charge **sans** la clé `crc32`, hex lowercase 8 chiffres). La sérialisation
/// passe par `serde_json::Value` (clés triées) ⇒ ordre d'octets déterministe,
/// donc CRC re-vérifiable à l'identique au boot.
pub fn build(vfs: &Vfs) -> Result<Vec<u8>, Reason> {
    let mut nodes = Map::new();
    for (path, f) in &vfs.files {
        if under_tmp(path) {
            continue;
        }
        nodes.insert(
            path.clone(),
            json!({
                "kind": "file",
                "mode": f.mode,
                "created_ms": f.created_ms,
                "modified_ms": f.modified_ms,
                "data_b64": crate::base64_encode(&f.data),
            }),
        );
    }
    let mut dirs_list: Vec<&String> = vfs.dirs.keys().filter(|d| !under_tmp(d)).collect();
    dirs_list.sort();
    let payload = json!({
        "generation": vfs.generation,
        "nodes": nodes,
        "dirs": dirs_list,
    });
    let s = serde_json::to_string(&payload).map_err(|_| Reason::Malformed)?;
    let crc = crate::crc32::crc32_hex(s.as_bytes());
    // ajoute la clé crc32 (en fin de charge)
    let mut s2 = s;
    s2.pop(); // retire '}'
    s2.push_str(",\"crc32\":\"");
    s2.push_str(&crc);
    s2.push_str("\"}");

    let mut out = Vec::with_capacity(8 + s2.len());
    out.extend_from_slice(b"WOS1");
    out.extend_from_slice(&sys_api::ABI_VERSION.to_le_bytes());
    out.extend_from_slice(s2.as_bytes());
    Ok(out)
}

/// Restaure un VFS depuis un snapshot binaire. Vérifie `WOS1`, l'ABI et le
/// CRC32 (§5.2 règle 6). En cas d'échec, l'appelant repart vide + warning.
pub fn restore(bytes: &[u8]) -> Result<Vfs, Reason> {
    if bytes.len() < 8 || &bytes[0..4] != b"WOS1" {
        return Err(Reason::Malformed);
    }
    let abi = u32::from_le_bytes(bytes[4..8].try_into().expect("4 octets"));
    if abi != sys_api::ABI_VERSION {
        return Err(Reason::Abi);
    }
    let payload_str = std::str::from_utf8(&bytes[8..]).map_err(|_| Reason::Malformed)?;
    let mut value: Value = serde_json::from_str(payload_str).map_err(|_| Reason::Malformed)?;
    let stored_crc = {
        let obj = value.as_object_mut().ok_or(Reason::Malformed)?;
        let crc = obj
            .get("crc32")
            .and_then(Value::as_str)
            .ok_or(Reason::Malformed)?
            .to_string();
        obj.remove("crc32");
        crc
    };
    let canonical = serde_json::to_string(&value).map_err(|_| Reason::Malformed)?;
    let computed = crate::crc32::crc32_hex(canonical.as_bytes());
    if computed != stored_crc {
        return Err(Reason::Checksum);
    }

    let mut vfs = Vfs::new();
    vfs.generation = value.get("generation").and_then(Value::as_u64).unwrap_or(0);

    // dossiers
    if let Some(dirs) = value.get("dirs").and_then(Value::as_array) {
        for d in dirs {
            if let Some(path) = d.as_str() {
                vfs.dirs.insert(
                    path.to_string(),
                    DirNode {
                        children: BTreeSet::new(),
                        mode: MODE_DIR,
                        created_ms: 0,
                        modified_ms: 0,
                        generation: vfs.generation,
                    },
                );
            }
        }
    }
    // (re)lie les enfants à leurs parents
    let dir_paths: Vec<String> = vfs.dirs.keys().cloned().collect();
    for path in dir_paths {
        if let (Some(parent), Some(name)) = (parent_dir(&path), path.rsplit('/').next()) {
            if let Some(d) = vfs.dirs.get_mut(&parent) {
                d.children.insert(name.to_string());
            }
        }
    }

    // fichiers
    if let Some(nodes) = value.get("nodes").and_then(Value::as_object) {
        for (path, node) in nodes {
            let data_b64 = node.get("data_b64").and_then(Value::as_str).unwrap_or("");
            let data = crate::base64_decode(data_b64).unwrap_or_default();
            let mode = node
                .get("mode")
                .and_then(Value::as_u64)
                .unwrap_or(u64::from(MODE_DIR)) as u16;
            let created_ms = node.get("created_ms").and_then(Value::as_u64).unwrap_or(0);
            let modified_ms = node.get("modified_ms").and_then(Value::as_u64).unwrap_or(0);
            vfs.total_bytes += data.len() as u64;
            vfs.files.insert(
                path.clone(),
                FileNode {
                    data,
                    mode,
                    created_ms,
                    modified_ms,
                    generation: vfs.generation,
                },
            );
            if let (Some(parent), Some(name)) = (parent_dir(path), path.rsplit('/').next()) {
                if let Some(d) = vfs.dirs.get_mut(&parent) {
                    d.children.insert(name.to_string());
                }
            }
        }
    }
    Ok(vfs)
}

/// Pas de temps de la tâche `fs.autosync` (write-behind, §5.7.5).
pub fn autosync_step(k: &mut Kernel, pid: Pid) -> StepOutcome {
    // Lecture seule : aucune écriture de snapshot (§5.7.5 verrou refusé).
    if k.read_only {
        if let Some(t) = k.tasks.get_mut(&pid) {
            t.blocked = Some(BlockReason::Sleep(u64::MAX));
        }
        return StepOutcome::Blocked;
    }
    // écriture en vol ⇒ on attend sa complétion
    if let Some(call_id) = k.sync_in_flight {
        if let Some(t) = k.tasks.get_mut(&pid) {
            t.blocked = Some(BlockReason::HostCall(call_id));
        }
        return StepOutcome::Blocked;
    }
    // débounce : 500 ms après la dernière mutation (ou force fs_sync)
    let debounce_ok =
        k.force_sync || k.uptime_ms.saturating_sub(k.last_mutation_uptime) >= DEBOUNCE_MS;
    if !k.dirty || !debounce_ok {
        let wake = if k.dirty {
            k.last_mutation_uptime.saturating_add(DEBOUNCE_MS)
        } else {
            k.uptime_ms.saturating_add(DEBOUNCE_MS)
        };
        if let Some(t) = k.tasks.get_mut(&pid) {
            t.blocked = Some(BlockReason::Sleep(wake));
        }
        return StepOutcome::Blocked;
    }
    // construit + émet storage.write
    let snap = match build(&k.vfs) {
        Ok(s) => s,
        Err(_) => {
            if let Some(t) = k.tasks.get_mut(&pid) {
                t.blocked = Some(BlockReason::Sleep(k.uptime_ms.saturating_add(DEBOUNCE_MS)));
            }
            return StepOutcome::Blocked;
        }
    };
    let data_b64 = crate::base64_encode(&snap);
    let call_id = k.issue(
        HostOp::StorageWrite,
        json!({ "path": "snapshot", "data_b64": data_b64 }),
    );
    k.sync_in_flight = Some(call_id);
    k.sync_emitted_uptime = k.uptime_ms;
    k.dirty = false; // une mutation pendant l'écriture remet dirty
    k.force_sync = false;
    k.last_sync_generation = k.vfs.generation;
    if let Some(t) = k.tasks.get_mut(&pid) {
        t.blocked = Some(BlockReason::HostCall(call_id));
    }
    StepOutcome::Blocked
}
