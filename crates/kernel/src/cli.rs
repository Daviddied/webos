//! Interpréteur de commandes (§5.6 groupe 0x60, ADR-011) : **une seule**
//! implémentation dans le noyau, clients minces (terminal UI + outil agent
//! `term.exec`). Grammaire v1 : `commande [args…]`, une paire `\"…\"`, pas de
//! pipes/`;`, redirection `>`/`>>` pour `echo` uniquement. 14 commandes (F-07) :
//! `help ls cd pwd cat echo mkdir touch rm ps kill uptime df tree`.
//!
//! Erreurs de commande rendues **dans `data`** : `ok:true`, `exit_code ∈ {1,2,3}`,
//! `stderr` préfixé `erreur: <NomErrno>: `. `ok:false` seulement si capacité
//! `term.exec` manquante (EACCES), `cwd` inexistant (ENOENT) ou `line` > 4 Kio
//! (E2BIG) — ces cas sont traités avant l'appel à [`exec`].

use serde_json::{json, Value};
use sys_api::{Capability, Errno, SysError, SysResult};

use crate::vfs::Ctx;
use crate::Kernel;

/// Troncature par flux (octets, §5.6).
const MAX_STREAM: usize = 16 * 1024;
/// Suffixe de troncature.
const TRUNC_SUFFIX: &str = "…[tronqué]";

/// Résultat d'exécution (TermResult, §5.6).
#[derive(Debug, Clone)]
pub struct TermResult {
    /// Sortie standard.
    pub stdout: String,
    /// Sortie d'erreur.
    pub stderr: String,
    /// Code de sortie (0 succès, 1 erreur commande, 2 grammaire, 3 permission).
    pub exit_code: i32,
    /// Répertoire de travail (résultant, pour `cd`).
    pub cwd: String,
}

/// Exécute une ligne de commande avec les capacités de l'appelant.
///
/// `cwd_arg` : cwd résolu depuis l'appelant (None ⇒ `/home/user`). Les erreurs
/// syscall-level (cwd inexistant) renvoient `Err` ; les erreurs de commande sont
/// rendues dans `Ok(TermResult)` avec `exit_code`.
pub fn exec(k: &mut Kernel, line: &str, cwd_arg: Option<&str>, ctx: &Ctx) -> SysResult<Value> {
    // cwd : défaut /home/user, sinon résolu + doit exister en dossier.
    let cwd = match cwd_arg {
        None => "/home/user".to_string(),
        Some(c) => {
            let n = crate::vfs::normalize(c)?;
            if !k.vfs.is_dir(&n) {
                return Err(SysError::new(Errno::Enoent, format!("cwd inexistant: {n}")));
            }
            n
        }
    };

    let tokens = tokenize(line);
    if tokens.is_empty() {
        return Ok(term_json(&TermResult {
            stdout: String::new(),
            stderr: String::new(),
            exit_code: 0,
            cwd,
        }));
    }

    // redirection `>` / `>>` (echo uniquement)
    let mut redirect: Option<(bool, String)> = None; // (append, cible brute)
    let mut cmd_tokens: Vec<String> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let t = &tokens[i];
        if t == ">" || t == ">>" {
            let append = t == ">>";
            let target = tokens.get(i + 1).cloned();
            match target {
                Some(tg) => {
                    redirect = Some((append, tg));
                    i += 2;
                    continue;
                }
                None => {
                    return Ok(err_json(Errno::Einval, "redirection sans cible", 2, &cwd));
                }
            }
        }
        cmd_tokens.push(t.clone());
        i += 1;
    }
    if cmd_tokens.is_empty() {
        return Ok(term_json(&TermResult {
            stdout: String::new(),
            stderr: String::new(),
            exit_code: 0,
            cwd,
        }));
    }

    let cmd = cmd_tokens[0].clone();
    let args = &cmd_tokens[1..];

    // redirection interdite hors echo
    if redirect.is_some() && cmd != "echo" {
        return Ok(err_json(
            Errno::Einval,
            "redirection supportée pour `echo` uniquement",
            2,
            &cwd,
        ));
    }

    match cmd.as_str() {
        "help" => cmd_help(&cwd),
        "pwd" => Ok(term_json(&TermResult {
            stdout: format!("{cwd}\n"),
            stderr: String::new(),
            exit_code: 0,
            cwd,
        })),
        "cd" => cmd_cd(k, args, &cwd),
        "ls" => cmd_ls(k, args, &cwd, ctx),
        "cat" => cmd_cat(k, args, &cwd, ctx),
        "echo" => cmd_echo(k, args, redirect.as_ref(), &cwd, ctx),
        "mkdir" => cmd_mkdir(k, args, &cwd, ctx),
        "touch" => cmd_touch(k, args, &cwd, ctx),
        "rm" => cmd_rm(k, args, &cwd, ctx),
        "ps" => cmd_ps(k, &cwd),
        "kill" => cmd_kill(k, args, &cwd),
        "uptime" => cmd_uptime(k, &cwd),
        "df" => cmd_df(k, &cwd),
        "tree" => cmd_tree(k, args, &cwd, ctx),
        other => Ok(err_json(
            Errno::Enoent,
            &format!("commande inconnue: {other}"),
            1,
            &cwd,
        )),
    }
}

// ---- commandes ----

fn cmd_help(cwd: &str) -> SysResult<Value> {
    let lines = [
        "help     — cette aide",
        "ls       — lister un dossier [chemin]",
        "cd       — changer de dossier [chemin] (défaut /home/user)",
        "pwd      — afficher le dossier courant",
        "cat      — afficher un fichier <chemin>",
        "echo     — afficher du texte, ou fichier via > / >>",
        "mkdir    — créer un dossier <chemin> (fs.admin)",
        "touch    — créer un fichier vide <chemin> (fs.write)",
        "rm       — supprimer <chemin> (fs.admin)",
        "ps       — lister les tâches",
        "kill     — terminer une tâche <pid>",
        "uptime   — uptime et horloge murale",
        "df       — occupation du VFS",
        "tree     — arborescence d'un dossier [chemin]",
    ];
    Ok(term_json(&TermResult {
        stdout: format!("{}\n", lines.join("\n")),
        stderr: String::new(),
        exit_code: 0,
        cwd: cwd.to_string(),
    }))
}

fn cmd_cd(k: &mut Kernel, args: &[String], cwd: &str) -> SysResult<Value> {
    let target = if args.is_empty() {
        "/home/user".to_string()
    } else {
        resolve_path(cwd, &args[0])?
    };
    if !k.vfs.is_dir(&target) {
        return Ok(err_json(
            Errno::Enoent,
            &format!("dossier inexistant: {target}"),
            1,
            cwd,
        ));
    }
    // `cd` réussi : le cwd résultant est la cible (le shell met à jour le sien).
    Ok(term_json(&TermResult {
        stdout: String::new(),
        stderr: String::new(),
        exit_code: 0,
        cwd: target,
    }))
}

fn cmd_ls(k: &mut Kernel, args: &[String], cwd: &str, ctx: &Ctx) -> SysResult<Value> {
    ctx.require(Capability::FsRead)?;
    let path = if args.is_empty() {
        cwd.to_string()
    } else {
        resolve_path(cwd, &args[0])?
    };
    let (entries, truncated) = match k.vfs.list(&path) {
        Ok(v) => v,
        Err(e) => return Ok(syserr_json(&e, 1, cwd)),
    };
    let mut out = String::new();
    for e in &entries {
        let marker = if e.kind == sys_api::NodeKind::Dir {
            '/'
        } else {
            ' '
        };
        out.push_str(&format!("{marker} {:<24} {:>8}\n", e.name, e.size));
    }
    if truncated {
        out.push_str("…[tronqué]\n");
    }
    Ok(term_json(&TermResult {
        stdout: truncate(&out),
        stderr: String::new(),
        exit_code: 0,
        cwd: cwd.to_string(),
    }))
}

fn cmd_cat(k: &mut Kernel, args: &[String], cwd: &str, ctx: &Ctx) -> SysResult<Value> {
    ctx.require(Capability::FsRead)?;
    if args.is_empty() {
        return Ok(err_json(Errno::Einval, "usage: cat <chemin>", 2, cwd));
    }
    let path = resolve_path(cwd, &args[0])?;
    // lecture par blocs de 64 Kio (vfs.read plafonne à 65536), rendu ≤ 16 Kio.
    let mut all: Vec<u8> = Vec::new();
    let mut offset = 0u64;
    loop {
        let (more, eof) = match k.vfs.read(&path, offset, 65536) {
            Ok(v) => v,
            Err(e) => {
                if all.is_empty() {
                    return Ok(syserr_json(&e, 1, cwd));
                }
                break;
            }
        };
        all.extend_from_slice(&more);
        if eof || more.is_empty() || all.len() >= MAX_STREAM {
            break;
        }
        offset += 65536;
    }
    let text = String::from_utf8_lossy(&all).to_string();
    Ok(term_json(&TermResult {
        stdout: truncate(&text),
        stderr: String::new(),
        exit_code: 0,
        cwd: cwd.to_string(),
    }))
}

#[allow(clippy::too_many_arguments)]
fn cmd_echo(
    k: &mut Kernel,
    args: &[String],
    redirect: Option<&(bool, String)>,
    cwd: &str,
    ctx: &Ctx,
) -> SysResult<Value> {
    let text = format!("{}\n", args.join(" "));
    match redirect {
        None => Ok(term_json(&TermResult {
            stdout: truncate(&text),
            stderr: String::new(),
            exit_code: 0,
            cwd: cwd.to_string(),
        })),
        Some((append, target_raw)) => {
            ctx.require(Capability::FsWrite)?;
            let target = resolve_path(cwd, target_raw)?;
            // agent : redirection hors /home/user interdite
            if !ctx.is_host && !target.starts_with("/home/user") {
                return Ok(err_json(
                    Errno::Eacces,
                    "redirection hors /home/user interdite",
                    3,
                    cwd,
                ));
            }
            let now = k.wall();
            if !*append {
                if k.vfs.exists(&target) {
                    if let Err(e) = k.vfs.truncate(&target, now) {
                        return Ok(syserr_json(&e, 1, cwd));
                    }
                } else if let Err(e) = k.vfs.touch(&target, now) {
                    return Ok(syserr_json(&e, 1, cwd));
                }
            }
            let bytes = text.as_bytes();
            if let Err(e) = k.vfs.write(
                &target,
                bytes,
                k.limits.max_file_bytes,
                k.limits.max_vfs_bytes,
                now,
            ) {
                return Ok(syserr_json(&e, 1, cwd));
            }
            k.mark_dirty();
            crate::syscalls::emit_fs_changed(
                k,
                &target,
                if *append { "modified" } else { "created" },
                None,
            );
            Ok(term_json(&TermResult {
                stdout: String::new(),
                stderr: String::new(),
                exit_code: 0,
                cwd: cwd.to_string(),
            }))
        }
    }
}

fn cmd_mkdir(k: &mut Kernel, args: &[String], cwd: &str, ctx: &Ctx) -> SysResult<Value> {
    // §5.6 : l'erreur de capacité CLI est rendue dans `data` (ok:true, exit_code 3),
    // pas au niveau du syscall `term_exec`.
    if let Err(e) = ctx.require(Capability::FsAdmin) {
        return Ok(syserr_json(&e, 3, cwd));
    }
    if args.is_empty() {
        return Ok(err_json(Errno::Einval, "usage: mkdir <chemin>", 2, cwd));
    }
    let path = resolve_path(cwd, &args[0])?;
    if !ctx.is_host && path.starts_with("/system") {
        return Ok(err_json(Errno::Eacces, "/system réservée à l'hôte", 3, cwd));
    }
    let now = k.wall();
    match k.vfs.mkdir(&path, false, now) {
        Ok(_) => {
            k.mark_dirty();
            crate::syscalls::emit_fs_changed(k, &path, "created", None);
            Ok(term_json(&TermResult {
                stdout: String::new(),
                stderr: String::new(),
                exit_code: 0,
                cwd: cwd.to_string(),
            }))
        }
        Err(e) => Ok(syserr_json(&e, 1, cwd)),
    }
}

fn cmd_touch(k: &mut Kernel, args: &[String], cwd: &str, ctx: &Ctx) -> SysResult<Value> {
    ctx.require(Capability::FsWrite)?;
    if args.is_empty() {
        return Ok(err_json(Errno::Einval, "usage: touch <chemin>", 2, cwd));
    }
    let path = resolve_path(cwd, &args[0])?;
    if !ctx.is_host && path.starts_with("/system") {
        return Ok(err_json(Errno::Eacces, "/system réservée à l'hôte", 3, cwd));
    }
    let now = k.wall();
    match k.vfs.touch(&path, now) {
        Ok(_) => {
            k.mark_dirty();
            crate::syscalls::emit_fs_changed(k, &path, "created", None);
            Ok(term_json(&TermResult {
                stdout: String::new(),
                stderr: String::new(),
                exit_code: 0,
                cwd: cwd.to_string(),
            }))
        }
        Err(e) => Ok(syserr_json(&e, 1, cwd)),
    }
}

fn cmd_rm(k: &mut Kernel, args: &[String], cwd: &str, ctx: &Ctx) -> SysResult<Value> {
    if let Err(e) = ctx.require(Capability::FsAdmin) {
        return Ok(syserr_json(&e, 3, cwd));
    }
    if args.is_empty() {
        return Ok(err_json(Errno::Einval, "usage: rm <chemin>", 2, cwd));
    }
    let path = resolve_path(cwd, &args[0])?;
    if !ctx.is_host && path.starts_with("/system") {
        return Ok(err_json(Errno::Eacces, "/system réservée à l'hôte", 3, cwd));
    }
    let in_use = k
        .fds
        .values()
        .any(|e| e.path == path || e.path.starts_with(&format!("{path}/")));
    if in_use {
        return Ok(err_json(
            Errno::Ebusy,
            "chemin avec fichiers ouverts",
            1,
            cwd,
        ));
    }
    match k.vfs.rm(&path, false) {
        Ok(_) => {
            k.mark_dirty();
            crate::syscalls::emit_fs_changed(k, &path, "deleted", None);
            Ok(term_json(&TermResult {
                stdout: String::new(),
                stderr: String::new(),
                exit_code: 0,
                cwd: cwd.to_string(),
            }))
        }
        Err(e) => Ok(syserr_json(&e, 1, cwd)),
    }
}

fn cmd_ps(k: &Kernel, cwd: &str) -> SysResult<Value> {
    let mut out = format!(
        "{:<6} {:<16} {:<14} {:<10} {:>8}\n",
        "PID", "NOM", "KIND", "ÉTAT", "TURNS"
    );
    let mut infos = k.task_list();
    infos.sort_by_key(|i| i.pid);
    for i in infos {
        out.push_str(&format!(
            "{:<6} {:<16} {:<14} {:<10} {:>8}\n",
            i.pid,
            i.name,
            i.kind,
            format!("{:?}", i.state).to_lowercase(),
            i.turns
        ));
    }
    Ok(term_json(&TermResult {
        stdout: truncate(&out),
        stderr: String::new(),
        exit_code: 0,
        cwd: cwd.to_string(),
    }))
}

fn cmd_kill(k: &mut Kernel, args: &[String], cwd: &str) -> SysResult<Value> {
    if args.is_empty() {
        return Ok(err_json(Errno::Einval, "usage: kill <pid>", 2, cwd));
    }
    let pid: u32 = match args[0].parse() {
        Ok(p) => p,
        Err(_) => return Ok(err_json(Errno::Einval, "pid invalide", 2, cwd)),
    };
    if pid == 0 || pid == 1 {
        return Ok(err_json(Errno::Eperm, "pid 0/1 protégé", 1, cwd));
    }
    if !k.tasks.contains_key(&pid) {
        return Ok(err_json(Errno::Enoent, "tâche inconnue", 1, cwd));
    }
    k.exit_task(pid, -15);
    Ok(term_json(&TermResult {
        stdout: String::new(),
        stderr: String::new(),
        exit_code: 0,
        cwd: cwd.to_string(),
    }))
}

fn cmd_uptime(k: &Kernel, cwd: &str) -> SysResult<Value> {
    let out = format!("uptime {} ms, horloge murale {} ms\n", k.uptime(), k.wall());
    Ok(term_json(&TermResult {
        stdout: out,
        stderr: String::new(),
        exit_code: 0,
        cwd: cwd.to_string(),
    }))
}

fn cmd_df(k: &Kernel, cwd: &str) -> SysResult<Value> {
    let out = format!(
        "VFS: {} fichier(s), {} octet(s) / quota {} octet(s)\n",
        k.vfs.file_count(),
        k.vfs.total_bytes,
        k.limits.max_vfs_bytes
    );
    Ok(term_json(&TermResult {
        stdout: out,
        stderr: String::new(),
        exit_code: 0,
        cwd: cwd.to_string(),
    }))
}

fn cmd_tree(k: &mut Kernel, args: &[String], cwd: &str, ctx: &Ctx) -> SysResult<Value> {
    ctx.require(Capability::FsRead)?;
    let root = if args.is_empty() {
        cwd.to_string()
    } else {
        resolve_path(cwd, &args[0])?
    };
    let mut out = String::new();
    let mut budget = 4096usize; // garde-fou
    tree_recur(k, &root, "", &mut out, &mut budget);
    Ok(term_json(&TermResult {
        stdout: truncate(&out),
        stderr: String::new(),
        exit_code: 0,
        cwd: cwd.to_string(),
    }))
}

fn tree_recur(k: &Kernel, path: &str, indent: &str, out: &mut String, budget: &mut usize) {
    if *budget == 0 {
        out.push_str("…[tronqué]\n");
        return;
    }
    let name = path.rsplit('/').next().unwrap_or("/").to_string();
    out.push_str(&format!("{indent}{name}\n"));
    *budget = budget.saturating_sub(1);
    if let Ok((entries, _)) = k.vfs.list(path) {
        for e in entries {
            if *budget == 0 {
                break;
            }
            tree_recur(k, &e.path, &format!("{indent}  "), out, budget);
        }
    }
}

// ---- helpers ----

/// Tokenizer v1 : espaces, une paire `\"…\"` (espaces internes préservés).
fn tokenize(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    let mut has = false;
    for ch in line.chars() {
        match ch {
            '"' => {
                in_quote = !in_quote;
                has = true;
            }
            c if c.is_whitespace() && !in_quote => {
                if has {
                    tokens.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        tokens.push(cur);
    }
    tokens
}

/// Résout un chemin (absolu ou relatif à `cwd`) et le normalise.
fn resolve_path(cwd: &str, arg: &str) -> SysResult<String> {
    let joined = if arg.starts_with('/') {
        arg.to_string()
    } else if cwd == "/" {
        format!("/{arg}")
    } else {
        format!("{cwd}/{arg}")
    };
    crate::vfs::normalize(&joined)
}

/// Tronque un flux à 16 Kio avec suffixe.
fn truncate(s: &str) -> String {
    if s.len() <= MAX_STREAM {
        return s.to_string();
    }
    let mut end = MAX_STREAM;
    while !s.is_char_boundary(end) && end > 0 {
        end -= 1;
    }
    format!("{}{TRUNC_SUFFIX}", &s[..end])
}

fn term_json(t: &TermResult) -> Value {
    json!({ "stdout": t.stdout, "stderr": t.stderr, "exit_code": t.exit_code, "cwd": t.cwd })
}

fn err_json(errno: Errno, msg: &str, exit_code: i32, cwd: &str) -> Value {
    json!({
        "stdout": "",
        "stderr": format!("erreur: {}: {}", errno.name(), msg),
        "exit_code": exit_code,
        "cwd": cwd,
    })
}

fn syserr_json(e: &SysError, exit_code: i32, cwd: &str) -> Value {
    json!({
        "stdout": "",
        "stderr": format!("erreur: {}: {}", e.code.name(), e.message),
        "exit_code": exit_code,
        "cwd": cwd,
    })
}
