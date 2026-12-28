//! Registre des 7 outils v1 (§5.8.1) : schémas JSON **normatifs** et handlers
//! typés exécutés via les syscalls du noyau, avec l'origine de la tâche
//! `agent.session` (capacités `fs.read`, `fs.write`, `term.exec`, `ui.control`).

use std::collections::VecDeque;

use base64::Engine;
use kernel::Kernel;
use serde_json::{json, Value};
use sys_api::{Capability, EffectClass, Errno, Pid, SC};

use crate::types::{ToolError, ToolResult};

/// Taille max du contenu renvoyé au LLM par `fs.read` / texte d'outil (64 Kio).
pub const TOOL_OUTPUT_MAX: usize = 64 * 1024;
/// Limite d'entrées cumulées de `fs.list`.
pub const FS_LIST_MAX_ENTRIES: usize = 500;
/// Bornes de débit `UiControl` par minute (§5.8.3).
pub const RATE_NOTIFY_PER_MIN: usize = 5;
/// Bornes de débit `UiControl` par minute (§5.8.3).
pub const RATE_OPEN_APP_PER_MIN: usize = 3;

/// Contexte d'exécution d'un outil : noyau + identité de la tâche appelante.
pub struct ToolCtx<'a> {
    /// Noyau (les outils passent par `syscall_as(pid, …)`).
    pub kernel: &'a mut Kernel,
    /// Tâche `agent.session` propriétaire.
    pub pid: Pid,
    /// Session (`"main"`).
    pub session: &'a str,
}

impl ToolCtx<'_> {
    fn sys(&mut self, nr: u32, args: Value) -> Result<Value, ToolError> {
        match self.kernel.syscall_as(self.pid, nr, args) {
            Ok(v) => Ok(v),
            Err(e) => Err(ToolError {
                code: "TOOL_FAILED".to_string(),
                message: format!("{}: {}", e.code.name(), e.message),
            }),
        }
    }
}

/// Trait d'outil (§5.8) — les 5 méthodes contractuelles + métadonnées
/// fournies (capacités, quota de débit, résumé d'audit).
pub trait Tool {
    /// Nom (`fs.read`, …).
    fn name(&self) -> &'static str;
    /// Description pour le LLM.
    fn description(&self) -> &'static str;
    /// JSON Schema des arguments (§5.8.1).
    fn schema(&self) -> Value;
    /// Classe d'effet.
    fn effect(&self) -> EffectClass;
    /// Exécution.
    fn call(&self, ctx: &mut ToolCtx<'_>, args: Value) -> ToolResult;

    // ---- métadonnées fournies ----
    /// Capacités noyau requises (§5.8.1).
    fn required_caps(&self) -> &'static [Capability] {
        &[]
    }
    /// Quota de débit `(max, fenêtre ms)` pour `UiControl`.
    fn rate_limit(&self) -> Option<(usize, u64)> {
        None
    }
    /// Résumé whitelisté **avant** exécution (utilisé pour un refus/timeout).
    fn summarize(&self, _args: &Value) -> Value {
        json!({})
    }
    /// Aperçu pour le dialogue de confirmation (§5.8.3) — jamais de secret.
    fn preview(&self, args: &Value) -> Value {
        json!({ "tool": self.name(), "args": args })
    }
}

fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

fn unb64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

/// Le résultat d'un syscall d'ouverture (`{fd, size}`) → `(fd, size)`.
fn fd_of(v: &Value) -> Option<u64> {
    v.get("fd").and_then(Value::as_u64)
}

// ============================================================================
// fs.read — ReadOnly
// ============================================================================

/// `fs.read` : lit un fichier (max 64 Kio, tronqué avec marqueur).
pub struct FsRead;

impl Tool for FsRead {
    fn name(&self) -> &'static str {
        "fs.read"
    }
    fn description(&self) -> &'static str {
        "Lit un fichier texte du VFS webos. Retourne son contenu (max 64 Kio, tronqué au-delà avec truncated=true). Chemin absolu obligatoire."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["path"],
            "properties": {
                "path": { "type": "string", "maxLength": 256, "description": "Chemin absolu, ex. /home/user/notes.md" }
            }
        })
    }
    fn effect(&self) -> EffectClass {
        EffectClass::ReadOnly
    }
    fn required_caps(&self) -> &'static [Capability] {
        &[Capability::FsRead]
    }
    fn summarize(&self, args: &Value) -> Value {
        json!({ "path": args.get("path").and_then(Value::as_str).unwrap_or("") })
    }
    fn call(&self, ctx: &mut ToolCtx<'_>, args: Value) -> ToolResult {
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let audit = |bytes: usize| json!({ "path": path.clone(), "bytes": bytes });

        let open = match ctx.sys(SC::FS_OPEN, json!({ "path": path, "read": true })) {
            Ok(v) => v,
            Err(e) => return ToolResult::err(&e.code, e.message, audit(0)),
        };
        let Some(fd) = fd_of(&open) else {
            return ToolResult::err("TOOL_FAILED", "EIO: fs_open sans fd", audit(0));
        };
        let size = open.get("size").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mut data: Vec<u8> = Vec::new();
        let mut offset: u64 = 0;
        let mut truncated = false;
        loop {
            let remaining = TOOL_OUTPUT_MAX.saturating_sub(data.len());
            if remaining == 0 {
                truncated = size > data.len();
                break;
            }
            let max = remaining.min(65_536) as u64;
            match ctx.sys(
                SC::FS_READ,
                json!({ "fd": fd, "offset": offset, "max": max }),
            ) {
                Ok(r) => {
                    let chunk = r
                        .get("data_b64")
                        .and_then(Value::as_str)
                        .and_then(unb64)
                        .unwrap_or_default();
                    let n = chunk.len();
                    data.extend_from_slice(&chunk);
                    offset += n as u64;
                    let eof = r.get("eof").and_then(Value::as_bool).unwrap_or(true);
                    if eof {
                        truncated = size > data.len();
                        break;
                    }
                    if n == 0 {
                        break;
                    }
                }
                Err(e) => {
                    let _ = ctx.sys(SC::FS_CLOSE, json!({ "fd": fd }));
                    return ToolResult::err(&e.code, e.message, audit(data.len()));
                }
            }
        }
        let _ = ctx.sys(SC::FS_CLOSE, json!({ "fd": fd }));

        let mut text = String::from_utf8_lossy(&data).into_owned();
        if truncated {
            text.push_str("\n…[tronqué]");
        }
        let payload = json!({
            "ok": true,
            "content": text,
            "bytes": data.len(),
            "truncated": truncated
        });
        let mut res = ToolResult::ok(&payload, audit(data.len()));
        res.output_truncated = truncated;
        res
    }
}

// ============================================================================
// fs.write — Mutating (confirmation obligatoire)
// ============================================================================

/// `fs.write` : écrit un fichier (modes `overwrite`, `create`, `append`).
pub struct FsWrite;

impl Tool for FsWrite {
    fn name(&self) -> &'static str {
        "fs.write"
    }
    fn description(&self) -> &'static str {
        "Crée ou écrit un fichier dans le VFS webos (chemin absolu, ex. /home/user/notes.md). mode=overwrite (défaut) remplace/crée ; mode=create échoue (EEXIST) si le fichier existe ; mode=append ajoute à la fin. Toute écriture exige la confirmation de l'utilisateur."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["path", "content"],
            "properties": {
                "path": { "type": "string", "maxLength": 256 },
                "content": { "type": "string", "maxLength": 65536 },
                "mode": { "type": "string", "enum": ["overwrite", "create", "append"], "default": "overwrite" }
            }
        })
    }
    fn effect(&self) -> EffectClass {
        EffectClass::Mutating
    }
    fn required_caps(&self) -> &'static [Capability] {
        &[Capability::FsWrite]
    }
    fn summarize(&self, args: &Value) -> Value {
        json!({
            "path": args.get("path").and_then(Value::as_str).unwrap_or(""),
            "bytes": args.get("content").and_then(Value::as_str).map(str::len).unwrap_or(0)
        })
    }
    fn preview(&self, args: &Value) -> Value {
        let content = args.get("content").and_then(Value::as_str).unwrap_or("");
        let preview: String = content.chars().take(512).collect();
        json!({
            "path": args.get("path"),
            "mode": args.get("mode").and_then(Value::as_str).unwrap_or("overwrite"),
            "bytes": content.len(),
            "preview": preview
        })
    }
    fn call(&self, ctx: &mut ToolCtx<'_>, args: Value) -> ToolResult {
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let content = args
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mode = args
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("overwrite")
            .to_string();
        let audit = |bytes: usize| json!({ "path": path.clone(), "bytes": bytes });

        // Existence préalable (pour `created`).
        let existed = ctx.sys(SC::FS_STAT, json!({ "path": path })).is_ok();

        let open_args = match mode.as_str() {
            "create" => json!({ "path": path, "write": true, "create": true, "exclusive": true }),
            "append" => json!({ "path": path, "write": true, "create": true }),
            _ => json!({ "path": path, "write": true, "create": true, "truncate": true }),
        };
        let open = match ctx.sys(SC::FS_OPEN, open_args) {
            Ok(v) => v,
            Err(e) => return ToolResult::err(&e.code, e.message, audit(0)),
        };
        let Some(fd) = fd_of(&open) else {
            return ToolResult::err("TOOL_FAILED", "EIO: fs_open sans fd", audit(0));
        };
        let mut written = 0usize;
        if !content.is_empty() {
            match ctx.sys(
                SC::FS_WRITE,
                json!({ "fd": fd, "data_b64": b64(content.as_bytes()) }),
            ) {
                Ok(w) => written = w.get("written").and_then(Value::as_u64).unwrap_or(0) as usize,
                Err(e) => {
                    let _ = ctx.sys(SC::FS_CLOSE, json!({ "fd": fd }));
                    return ToolResult::err(&e.code, e.message, audit(0));
                }
            }
        }
        let _ = ctx.sys(SC::FS_CLOSE, json!({ "fd": fd }));

        let created = !existed;
        let payload = json!({
            "ok": true,
            "path": path,
            "bytes_written": written,
            "created": created
        });
        ToolResult::ok(&payload, audit(written))
    }
}

// ============================================================================
// fs.list — ReadOnly (BFS sur depth niveaux)
// ============================================================================

/// `fs.list` : liste un dossier (BFS, profondeur 1..=3, ≤ 500 entrées).
pub struct FsList;

impl Tool for FsList {
    fn name(&self) -> &'static str {
        "fs.list"
    }
    fn description(&self) -> &'static str {
        "Liste le contenu d'un dossier du VFS webos (chemin absolu). depth 1..=3 (défaut 1) ; max 500 entrées cumulées, truncated=true au-delà."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["path"],
            "properties": {
                "path": { "type": "string", "maxLength": 256 },
                "depth": { "type": "integer", "minimum": 1, "maximum": 3, "default": 1 }
            }
        })
    }
    fn effect(&self) -> EffectClass {
        EffectClass::ReadOnly
    }
    fn required_caps(&self) -> &'static [Capability] {
        &[Capability::FsRead]
    }
    fn summarize(&self, args: &Value) -> Value {
        json!({ "path": args.get("path").and_then(Value::as_str).unwrap_or("") })
    }
    fn call(&self, ctx: &mut ToolCtx<'_>, args: Value) -> ToolResult {
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let depth = args
            .get("depth")
            .and_then(Value::as_u64)
            .unwrap_or(1)
            .clamp(1, 3) as usize;
        let audit = json!({ "path": path });

        let mut entries: Vec<Value> = Vec::new();
        let mut truncated = false;
        let mut queue: VecDeque<(String, usize)> = VecDeque::new();
        queue.push_back((path.clone(), 1));
        'bfs: while let Some((dir, level)) = queue.pop_front() {
            let listing = match ctx.sys(SC::FS_LIST, json!({ "path": dir })) {
                Ok(v) => v,
                Err(e) => return ToolResult::err(&e.code, e.message, audit),
            };
            if listing.get("truncated").and_then(Value::as_bool) == Some(true) {
                truncated = true;
            }
            let Some(list) = listing.get("entries").and_then(Value::as_array) else {
                continue;
            };
            for e in list {
                if entries.len() >= FS_LIST_MAX_ENTRIES {
                    truncated = true;
                    break 'bfs;
                }
                let kind = e.get("kind").and_then(Value::as_str).unwrap_or("file");
                let entry_path = e
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                entries.push(json!({
                    "name": e.get("name").and_then(Value::as_str).unwrap_or(""),
                    "path": entry_path,
                    "kind": kind,
                    "size": e.get("size").and_then(Value::as_u64).unwrap_or(0)
                }));
                if kind == "dir" && level < depth {
                    queue.push_back((entry_path, level + 1));
                }
            }
        }
        let payload = json!({
            "ok": true,
            "entries": entries,
            "count": entries.len(),
            "truncated": truncated
        });
        let mut res = ToolResult::ok(&payload, audit);
        res.output_truncated = truncated;
        res
    }
}

// ============================================================================
// term.exec — Mutating (confirmation obligatoire)
// ============================================================================

/// `term.exec` : exécute une ligne de la CLI webos (14 commandes v1).
pub struct TermExec;

impl Tool for TermExec {
    fn name(&self) -> &'static str {
        "term.exec"
    }
    fn description(&self) -> &'static str {
        "Exécute une commande de la CLI webos (help, ls, cd, pwd, cat, echo, mkdir, touch, rm, ps, kill, uptime, df, tree). Pas de pipes ni de ;. cwd par défaut /home/user. Toute exécution exige la confirmation de l'utilisateur."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["command"],
            "properties": {
                "command": { "type": "string", "minLength": 1, "maxLength": 4096 },
                "cwd": { "type": "string", "maxLength": 256, "default": "/home/user" }
            }
        })
    }
    fn effect(&self) -> EffectClass {
        EffectClass::Mutating
    }
    fn required_caps(&self) -> &'static [Capability] {
        &[
            Capability::FsRead,
            Capability::FsWrite,
            Capability::TermExec,
        ]
    }
    fn summarize(&self, args: &Value) -> Value {
        let cmd = args.get("command").and_then(Value::as_str).unwrap_or("");
        json!({ "command": cmd.chars().take(80).collect::<String>() })
    }
    fn preview(&self, args: &Value) -> Value {
        json!({
            "command": args.get("command"),
            "cwd": args.get("cwd").and_then(Value::as_str).unwrap_or("/home/user")
        })
    }
    fn call(&self, ctx: &mut ToolCtx<'_>, args: Value) -> ToolResult {
        let command = args
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let cwd = args
            .get("cwd")
            .and_then(Value::as_str)
            .unwrap_or("/home/user")
            .to_string();
        let summary = |exit_code: i64| {
            json!({
                "command": command.chars().take(80).collect::<String>(),
                "exit_code": exit_code
            })
        };
        match ctx.sys(SC::TERM_EXEC, json!({ "line": command, "cwd": cwd })) {
            Ok(v) => {
                let exit_code = v.get("exit_code").and_then(Value::as_i64).unwrap_or(0);
                let stdout = v.get("stdout").and_then(Value::as_str).unwrap_or("");
                let stderr = v.get("stderr").and_then(Value::as_str).unwrap_or("");
                let out_cwd = v.get("cwd").and_then(Value::as_str).unwrap_or("/home/user");
                let payload = json!({
                    "ok": true,
                    "stdout": stdout,
                    "stderr": stderr,
                    "exit_code": exit_code,
                    "cwd": out_cwd
                });
                ToolResult::ok(&payload, summary(exit_code))
            }
            Err(e) => ToolResult::err(&e.code, e.message, summary(-1)),
        }
    }
}

// ============================================================================
// ui.notify — UiControl (limité 5/min, pas de confirmation)
// ============================================================================

/// `ui.notify` : publie `ui.notify` sur le bus (notification UI).
pub struct UiNotify;

impl Tool for UiNotify {
    fn name(&self) -> &'static str {
        "ui.notify"
    }
    fn description(&self) -> &'static str {
        "Affiche une notification dans le centre de notifications webos (level info|warn|error, title ≤ 80, body ≤ 400). Limité à 5 notifications/minute."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["level", "title"],
            "properties": {
                "level": { "type": "string", "enum": ["info", "warn", "error"] },
                "title": { "type": "string", "maxLength": 80 },
                "body": { "type": "string", "maxLength": 400 }
            }
        })
    }
    fn effect(&self) -> EffectClass {
        EffectClass::UiControl
    }
    fn required_caps(&self) -> &'static [Capability] {
        &[Capability::UiControl]
    }
    fn rate_limit(&self) -> Option<(usize, u64)> {
        Some((RATE_NOTIFY_PER_MIN, 60_000))
    }
    fn summarize(&self, _args: &Value) -> Value {
        json!({})
    }
    fn call(&self, ctx: &mut ToolCtx<'_>, args: Value) -> ToolResult {
        let mut payload = json!({
            "level": args.get("level").and_then(Value::as_str).unwrap_or("info"),
            "title": args.get("title").and_then(Value::as_str).unwrap_or(""),
            "source": "agent"
        });
        if let Some(body) = args.get("body").and_then(Value::as_str) {
            payload["body"] = json!(body);
        }
        match ctx.sys(
            SC::BUS_PUBLISH,
            json!({ "topic": "ui.notify", "payload": payload }),
        ) {
            Ok(_) => ToolResult::ok(&json!({ "ok": true, "delivered": true }), json!({})),
            Err(e) => ToolResult::err(&e.code, e.message, json!({})),
        }
    }
}

// ============================================================================
// ui.open_app — UiControl (limité 3/min, pas de confirmation)
// ============================================================================

/// `ui.open_app` : publie `ui.open_app` sur le bus (ouvre/focalise une app).
pub struct UiOpenApp;

impl Tool for UiOpenApp {
    fn name(&self) -> &'static str {
        "ui.open_app"
    }
    fn description(&self) -> &'static str {
        "Ouvre ou focalise une application webos : terminal, files, editor, calc, settings, assistant. args doit être {} en v1. Limité à 3 ouvertures/minute."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["app"],
            "properties": {
                "app": { "type": "string", "enum": ["terminal", "files", "editor", "calc", "settings", "assistant"] },
                "args": { "type": "object", "maxProperties": 0, "description": "Réservé v2 — doit être {} en v1" }
            }
        })
    }
    fn effect(&self) -> EffectClass {
        EffectClass::UiControl
    }
    fn required_caps(&self) -> &'static [Capability] {
        &[Capability::UiControl]
    }
    fn rate_limit(&self) -> Option<(usize, u64)> {
        Some((RATE_OPEN_APP_PER_MIN, 60_000))
    }
    fn summarize(&self, args: &Value) -> Value {
        json!({ "app": args.get("app").and_then(Value::as_str).unwrap_or("") })
    }
    fn call(&self, ctx: &mut ToolCtx<'_>, args: Value) -> ToolResult {
        let app = args
            .get("app")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let audit = json!({ "app": app.clone() });
        let app_args = args.get("args").cloned().unwrap_or_else(|| json!({}));
        match ctx.sys(
            SC::BUS_PUBLISH,
            json!({
                "topic": "ui.open_app",
                "payload": { "app": app, "args": app_args }
            }),
        ) {
            Ok(_) => ToolResult::ok(&json!({ "ok": true, "opened": true }), audit),
            Err(e) => ToolResult::err(&e.code, e.message, audit),
        }
    }
}

// ============================================================================
// sys.uptime — ReadOnly
// ============================================================================

/// `sys.uptime` : retourne `{uptime_ms, wall_ms, generation}`.
pub struct SysUptime;

impl Tool for SysUptime {
    fn name(&self) -> &'static str {
        "sys.uptime"
    }
    fn description(&self) -> &'static str {
        "Retourne l'uptime du noyau (ms), l'horloge murale (ms epoch) et la génération VFS courante."
    }
    fn schema(&self) -> Value {
        json!({ "type": "object", "additionalProperties": false, "properties": {} })
    }
    fn effect(&self) -> EffectClass {
        EffectClass::ReadOnly
    }
    fn call(&self, ctx: &mut ToolCtx<'_>, _args: Value) -> ToolResult {
        match ctx.sys(SC::SYS_UPTIME, json!({})) {
            Ok(v) => ToolResult::ok(
                &json!({
                    "ok": true,
                    "uptime_ms": v.get("uptime_ms").and_then(Value::as_u64).unwrap_or(0),
                    "wall_ms": v.get("wall_ms").and_then(Value::as_u64).unwrap_or(0),
                    "generation": v.get("generation").and_then(Value::as_u64).unwrap_or(0)
                }),
                json!({}),
            ),
            Err(e) => ToolResult::err(&e.code, e.message, json!({})),
        }
    }
}

// ============================================================================
// Registre
// ============================================================================

/// Registre des outils exposés au LLM (ordre stable : 7 outils §5.8.1).
pub struct ToolRegistry {
    tools: Vec<Box<dyn Tool>>,
}

impl ToolRegistry {
    /// Construit le registre des 7 outils v1.
    #[must_use]
    pub fn v1() -> Self {
        Self {
            tools: vec![
                Box::new(FsRead),
                Box::new(FsWrite),
                Box::new(FsList),
                Box::new(TermExec),
                Box::new(UiNotify),
                Box::new(UiOpenApp),
                Box::new(SysUptime),
            ],
        }
    }

    /// Outil par nom.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&dyn Tool> {
        self.tools
            .iter()
            .find(|t| t.name() == name)
            .map(|b| b.as_ref())
    }

    /// Noms des outils (ordre du registre).
    #[must_use]
    pub fn names(&self) -> Vec<&'static str> {
        self.tools.iter().map(|t| t.name()).collect()
    }

    /// Spécifications `ToolSpec` pour le LLM.
    #[must_use]
    pub fn specs(&self) -> Vec<crate::types::ToolSpec> {
        self.tools
            .iter()
            .map(|t| crate::types::ToolSpec {
                name: t.name().to_string(),
                description: t.description().to_string(),
                parameters: t.schema(),
            })
            .collect()
    }
}

/// Mapping d'une `ToolError` vers le code d'audit (`error`).
#[must_use]
pub fn audit_error_code(err: &ToolError) -> String {
    if err.code == "TOOL_FAILED" {
        // Préfixe Errno noyau si présent (`ENOENT: …`).
        err.message
            .split(':')
            .next()
            .filter(|p| {
                p.chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            })
            .unwrap_or("TOOL_FAILED")
            .to_string()
    } else {
        err.code.clone()
    }
}

/// Aide : le code Errno est-il (nom stable) ?
#[must_use]
pub fn errno_name(e: Errno) -> &'static str {
    e.name()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_has_exactly_seven_tools_with_expected_effects() {
        let r = ToolRegistry::v1();
        assert_eq!(
            r.names(),
            vec![
                "fs.read",
                "fs.write",
                "fs.list",
                "term.exec",
                "ui.notify",
                "ui.open_app",
                "sys.uptime"
            ]
        );
        let eff = |n: &str| r.get(n).unwrap().effect();
        assert_eq!(eff("fs.read"), EffectClass::ReadOnly);
        assert_eq!(eff("fs.write"), EffectClass::Mutating);
        assert_eq!(eff("fs.list"), EffectClass::ReadOnly);
        assert_eq!(eff("term.exec"), EffectClass::Mutating);
        assert_eq!(eff("ui.notify"), EffectClass::UiControl);
        assert_eq!(eff("ui.open_app"), EffectClass::UiControl);
        assert_eq!(eff("sys.uptime"), EffectClass::ReadOnly);
    }

    #[test]
    fn schemas_are_closed_objects() {
        let r = ToolRegistry::v1();
        for name in r.names() {
            let s = r.get(name).unwrap().schema();
            assert_eq!(s["type"], json!("object"), "{name}");
            assert_eq!(s["additionalProperties"], json!(false), "{name}");
        }
    }

    #[test]
    fn fs_write_preview_truncates_to_512_chars() {
        let long = "a".repeat(600);
        let p = FsWrite.preview(&json!({ "path": "/home/user/a.md", "content": long }));
        assert_eq!(p["preview"].as_str().unwrap().chars().count(), 512);
        assert_eq!(p["bytes"], json!(600));
    }
}
