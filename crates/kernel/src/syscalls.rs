//! Dispatch des 39 syscalls (§5.6). Chaque handler respecte l'origine (H/T/H+T)
//! et les capacités (§5.1). En cas de doute sur un contrat, §5 gagne.

use serde_json::{json, Value};
use sys_api::{topic, Capability, ChannelId, Errno, Fd, Pid, SubId, SysError, SysResult, SC};

use crate::vfs::Ctx;
use crate::{Kernel, Origin};

/// Origine → pid appelant (None = hôte).
fn caller_pid(origin: Origin) -> Option<Pid> {
    match origin {
        Origin::Host => None,
        Origin::Task(pid) => Some(pid),
    }
}

/// Exige une origine tâche, sinon `EPERM`.
fn expect_task(origin: Origin) -> SysResult<Pid> {
    match origin {
        Origin::Task(pid) => Ok(pid),
        Origin::Host => Err(SysError::new(Errno::Eperm, "réservé aux tâches")),
    }
}

/// Exige une origine hôte, sinon `EPERM`.
fn expect_host(origin: Origin) -> SysResult<()> {
    match origin {
        Origin::Host => Ok(()),
        Origin::Task(_) => Err(SysError::new(Errno::Eperm, "réservé à l'hôte")),
    }
}

/// Contexte d'appel (capacités + protection hôte).
fn ctx_of(k: &Kernel, origin: Origin) -> Ctx {
    match origin {
        Origin::Host => Ctx::host(),
        Origin::Task(pid) => k.task_ctx(pid),
    }
}

fn cap_name(c: Capability) -> &'static str {
    match c {
        Capability::FsRead => "fs.read",
        Capability::FsWrite => "fs.write",
        Capability::FsAdmin => "fs.admin",
        Capability::TermExec => "term.exec",
        Capability::UiControl => "ui.control",
        Capability::NetLlm => "net.llm",
        Capability::AgentControl => "agent.control",
    }
}

/// Publie un `fs.changed` après mutation.
pub(crate) fn emit_fs_changed(k: &mut Kernel, path: &str, kind: &str, from: Option<&str>) {
    let mut payload = json!({ "path": path, "kind": kind, "generation": k.generation() });
    if let Some(f) = from {
        payload["from"] = json!(f);
    }
    k.emit_kernel_event(topic::FS_CHANGED, payload);
}

/// Dispatch principal.
pub fn dispatch(k: &mut Kernel, nr: u32, args: Value, origin: Origin) -> SysResult<Value> {
    match nr {
        SC::SPAWN => sc_spawn(k, args, origin),
        SC::EXIT => sc_exit(k, origin),
        SC::YIELD => sc_yield(k, origin),
        SC::KILL => sc_kill(k, args, origin),
        SC::TASK_LIST => sc_task_list(k),
        SC::TASK_INFO => sc_task_info(k, args),
        SC::SLEEP => sc_sleep(k, args, origin),
        SC::JOIN => sc_join(k, args, origin),
        SC::SYS_ABI => {
            Ok(json!({ "abi": sys_api::ABI_VERSION, "version": env!("CARGO_PKG_VERSION") }))
        }

        SC::CHANNEL_CREATE => sc_channel_create(k, args),
        SC::CHANNEL_SEND => sc_channel_send(k, args, origin),
        SC::CHANNEL_RECV => sc_channel_recv(k, args, origin),
        SC::CHANNEL_CLOSE => sc_channel_close(k, args),
        SC::BUS_PUBLISH => sc_bus_publish(k, args, origin),
        SC::BUS_SUBSCRIBE => sc_bus_subscribe(k, args, origin),
        SC::BUS_UNSUBSCRIBE => sc_bus_unsubscribe(k, args),

        SC::FS_OPEN => sc_fs_open(k, args, origin),
        SC::FS_READ => sc_fs_read(k, args, origin),
        SC::FS_WRITE => sc_fs_write(k, args, origin),
        SC::FS_CLOSE => sc_fs_close(k, args, origin),
        SC::FS_STAT => sc_fs_stat(k, args, origin),
        SC::FS_LIST => sc_fs_list(k, args, origin),
        SC::FS_MKDIR => sc_fs_mkdir(k, args, origin),
        SC::FS_RM => sc_fs_rm(k, args, origin),
        SC::FS_RENAME => sc_fs_rename(k, args, origin),
        SC::FS_WATCH => sc_fs_watch(k, args, origin),
        SC::FS_UNWATCH => sc_bus_unsubscribe(k, args),
        SC::FS_SYNC => sc_fs_sync(k),

        SC::SYS_UPTIME => Ok(json!({
            "uptime_ms": k.uptime(),
            "wall_ms": k.wall(),
            "generation": k.generation(),
        })),
        SC::SYS_STATS => sc_sys_stats(k),
        SC::SYS_LOG => sc_sys_log(k, args),
        SC::SYS_RANDOM => sc_sys_random(k, args),

        SC::AGENT_CONFIGURE => sc_agent_configure(k, args, origin),
        SC::AGENT_SEND => sc_agent_send(k, args, origin),
        SC::AGENT_CANCEL => sc_agent_cancel(k, args, origin),
        SC::AGENT_CONFIRM => sc_agent_confirm(k, args, origin),
        SC::AGENT_STATE => sc_agent_state(k, args, origin),
        SC::AGENT_AUDIT => sc_agent_audit(k, args),

        SC::TERM_EXEC => sc_term_exec(k, args, origin),

        _ => Err(SysError::new(
            Errno::Enosys,
            format!("syscall inconnue: {nr:#04x}"),
        )),
    }
}

// ---- groupe 0x00 : tâches ----

const KINDS: [&str; 4] = ["init", "fs.autosync", "agent.session", "demo.counter"];

fn parse_caps(args: &Value) -> SysResult<Vec<Capability>> {
    match args.get("caps") {
        None | Some(Value::Null) => Ok(vec![]),
        Some(v) => serde_json::from_value::<Vec<Capability>>(v.clone())
            .map_err(|_| SysError::new(Errno::Einval, "caps invalides")),
    }
}

fn sc_spawn(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let kind = args
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "kind requis"))?;
    if !KINDS.contains(&kind) {
        return Err(SysError::new(
            Errno::Einval,
            format!("kind inconnu: {kind}"),
        ));
    }
    let name = args.get("name").and_then(Value::as_str).unwrap_or(kind);
    if name.len() > 32 {
        return Err(SysError::new(Errno::Einval, "name > 32 octets"));
    }
    if k.tasks.len() as u32 >= k.limits.max_tasks {
        return Err(SysError::new(Errno::Enomem, "max_tasks atteint"));
    }
    let requested = parse_caps(&args)?;
    let allowed = Kernel::kind_caps(kind);
    for cap in &requested {
        if !allowed.contains(cap) {
            return Err(SysError::new(
                Errno::Eperm,
                format!("capacité {} non autorisée pour {kind}", cap_name(*cap)),
            ));
        }
        if let Origin::Task(pid) = origin {
            let has = k.tasks.get(&pid).is_some_and(|t| t.caps.contains(cap));
            if !has {
                return Err(SysError::new(
                    Errno::Eperm,
                    "capacité hors périmètre de l'appelant",
                ));
            }
        }
    }
    let mut target = 0u64;
    if kind == "demo.counter" {
        target = args
            .get("args")
            .and_then(|a| a.get("n"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if target == 0 {
            return Err(SysError::new(
                Errno::Einval,
                "demo.counter exige args.n > 0",
            ));
        }
    }
    let parent = caller_pid(origin);
    let pid = k.alloc_pid();
    let inbox = k.create_channel(16);
    let task = crate::scheduler::Task {
        pid,
        name: name.to_string(),
        kind: kind.to_string(),
        state: sys_api::TaskState::Ready,
        parent,
        caps: requested,
        turns: 0,
        created_uptime_ms: k.uptime(),
        exit_code: None,
        inbox,
        blocked: None,
        counter: 0,
        target,
        kill_term: false,
        zombie_since_tick: 0,
    };
    k.tasks.insert(pid, task);
    k.ready.push_back(pid);
    k.emit_kernel_event(
        topic::TASK_SPAWNED,
        json!({ "pid": pid, "name": name, "kind": kind, "parent": parent }),
    );
    Ok(json!({ "pid": pid, "inbox": inbox }))
}

fn sc_exit(k: &mut Kernel, origin: Origin) -> SysResult<Value> {
    let pid = expect_task(origin)?;
    if !k.tasks.contains_key(&pid) {
        return Err(SysError::new(Errno::Enoent, "tâche inconnue"));
    }
    k.exit_task(pid, 0);
    Ok(json!({}))
}

fn sc_yield(k: &mut Kernel, origin: Origin) -> SysResult<Value> {
    let pid = expect_task(origin)?;
    if let Some(t) = k.tasks.get_mut(&pid) {
        if t.state == sys_api::TaskState::Running {
            t.state = sys_api::TaskState::Ready;
            t.turns += 1;
            if !k.ready.contains(&pid) {
                k.ready.push_back(pid);
            }
        }
    }
    Ok(json!({}))
}

fn sc_kill(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let _ = origin; // H+T
    let pid = args
        .get("pid")
        .and_then(Value::as_u64)
        .ok_or_else(|| SysError::new(Errno::Einval, "pid requis"))? as Pid;
    if pid == 0 || pid == 1 {
        return Err(SysError::new(Errno::Eperm, "pid 0/1 protégé"));
    }
    let signal = args.get("signal").and_then(Value::as_str).unwrap_or("term");
    if !k.tasks.contains_key(&pid) {
        return Err(SysError::new(Errno::Enoent, "tâche inconnue"));
    }
    let code = if signal == "kill" { -9 } else { -15 };
    k.exit_task(pid, code);
    Ok(json!({}))
}

fn sc_task_list(k: &mut Kernel) -> SysResult<Value> {
    Ok(json!({ "tasks": k.task_list() }))
}

fn sc_task_info(k: &mut Kernel, args: Value) -> SysResult<Value> {
    let pid = args
        .get("pid")
        .and_then(Value::as_u64)
        .ok_or_else(|| SysError::new(Errno::Einval, "pid requis"))? as Pid;
    match k.task_info(pid) {
        Some(info) => {
            serde_json::to_value(info).map_err(|_| SysError::new(Errno::Eio, "sérialisation"))
        }
        None => Err(SysError::new(Errno::Enoent, "tâche inconnue")),
    }
}

fn sc_sleep(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let pid = expect_task(origin)?;
    let ms = args
        .get("ms")
        .and_then(Value::as_u64)
        .ok_or_else(|| SysError::new(Errno::Einval, "ms requis"))?;
    if ms == 0 || ms > 60_000 {
        return Err(SysError::new(Errno::Einval, "ms hors 1..60000"));
    }
    let deadline = k.uptime() + ms;
    if let Some(t) = k.tasks.get_mut(&pid) {
        t.blocked = Some(crate::scheduler::BlockReason::Sleep(deadline));
    }
    Ok(json!({ "status": "blocked" }))
}

fn sc_join(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let caller = expect_task(origin)?;
    let target = args
        .get("pid")
        .and_then(Value::as_u64)
        .ok_or_else(|| SysError::new(Errno::Einval, "pid requis"))? as Pid;
    if target == caller {
        return Err(SysError::new(Errno::Eperm, "auto-join interdit"));
    }
    if let Some(t) = k.tasks.get(&target) {
        if t.state == sys_api::TaskState::Zombie {
            let code = t.exit_code.unwrap_or(0);
            k.reap_pid(target);
            return Ok(json!({ "code": code }));
        }
        return Err(SysError::new(
            Errno::Ebusy,
            "cible encore active (réessayer)",
        ));
    }
    if let Some(&code) = k.recent_exits.get(&target) {
        return Ok(json!({ "code": code }));
    }
    Err(SysError::new(Errno::Enoent, "tâche inconnue"))
}

// ---- groupe 0x10 : IPC ----

fn sc_channel_create(k: &mut Kernel, args: Value) -> SysResult<Value> {
    let capacity = args.get("capacity").and_then(Value::as_u64).unwrap_or(16) as usize;
    if !(1..=1024).contains(&capacity) {
        return Err(SysError::new(Errno::Einval, "capacity hors 1..1024"));
    }
    let id = k.create_channel(capacity);
    Ok(json!({ "channel": id }))
}

fn sc_channel_send(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let channel =
        args.get("channel")
            .and_then(Value::as_u64)
            .ok_or_else(|| SysError::new(Errno::Einval, "channel requis"))? as ChannelId;
    let kind = args
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "kind requis"))?;
    if kind.len() > 64 {
        return Err(SysError::new(Errno::Einval, "kind > 64 octets"));
    }
    let payload = args.get("payload").cloned().unwrap_or(Value::Null);
    if !payload.is_object() && !payload.is_null() {
        return Err(SysError::new(Errno::Einval, "payload doit être un objet"));
    }
    let size = serde_json::to_string(&payload)
        .map(|s| s.len())
        .unwrap_or(0);
    if size > sys_api::MAX_IPC_MESSAGE_BYTES {
        return Err(SysError::new(Errno::E2big, "message > 64 Kio"));
    }
    let block = args.get("block").and_then(Value::as_bool).unwrap_or(false);
    let to = args.get("to").and_then(Value::as_u64).unwrap_or(0) as Pid;
    let env = sys_api::Envelope {
        from: caller_pid(origin).unwrap_or(0),
        to,
        kind: kind.to_string(),
        payload,
        reply_to: None,
    };
    k.channel_send_raw(channel, env, block, caller_pid(origin))
}

fn sc_channel_recv(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let channel =
        args.get("channel")
            .and_then(Value::as_u64)
            .ok_or_else(|| SysError::new(Errno::Einval, "channel requis"))? as ChannelId;
    let block = args.get("block").and_then(Value::as_bool).unwrap_or(false);
    let timeout_ms = args.get("timeout_ms").and_then(Value::as_u64);
    k.channel_recv_raw(channel, block, timeout_ms, caller_pid(origin))
}

fn sc_channel_close(k: &mut Kernel, args: Value) -> SysResult<Value> {
    let channel =
        args.get("channel")
            .and_then(Value::as_u64)
            .ok_or_else(|| SysError::new(Errno::Einval, "channel requis"))? as ChannelId;
    k.channel_close_raw(channel)
}

fn sc_bus_publish(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let t = args
        .get("topic")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "topic requis"))?;
    let payload = args.get("payload").cloned().unwrap_or(json!({}));
    let size = serde_json::to_string(&payload)
        .map(|s| s.len())
        .unwrap_or(0);
    if size > sys_api::MAX_EVENT_PAYLOAD_BYTES {
        return Err(SysError::new(Errno::E2big, "payload > 16 Kio"));
    }
    let prefix = t.split('.').next().unwrap_or("");
    match prefix {
        "fs" | "task" | "sys" | "agent" => {
            return Err(SysError::new(
                Errno::Eacces,
                format!("topics {prefix}.* réservés"),
            ))
        }
        "ui" => ctx_of(k, origin).require(Capability::UiControl)?,
        _ => {}
    }
    k.bus_publish(t, payload)?;
    Ok(json!({}))
}

fn sc_bus_subscribe(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let pattern = args
        .get("pattern")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "pattern requis"))?;
    let sink = args.get("sink").and_then(Value::as_str).unwrap_or("host");
    let prefix = args
        .get("prefix")
        .and_then(Value::as_str)
        .map(|s| s.to_string());
    let (to_host, target_pid) = match sink {
        "host" => (true, 0),
        "task" => {
            let pid = expect_task(origin)?;
            (false, pid)
        }
        _ => return Err(SysError::new(Errno::Einval, "sink doit être host|task")),
    };
    let sub = k.bus_subscribe(pattern, to_host, target_pid, prefix)?;
    Ok(json!({ "sub": sub }))
}

fn sc_bus_unsubscribe(k: &mut Kernel, args: Value) -> SysResult<Value> {
    let sub = args
        .get("sub")
        .and_then(Value::as_u64)
        .ok_or_else(|| SysError::new(Errno::Einval, "sub requis"))? as SubId;
    k.bus_unsubscribe(sub)?;
    Ok(json!({}))
}

// ---- groupe 0x20 : VFS ----

fn ensure_not_system_for_task(ctx: &Ctx, path: &str) -> SysResult<()> {
    if !ctx.is_host && path.starts_with("/system") {
        return Err(SysError::new(Errno::Eacces, "/system réservée à l'hôte"));
    }
    Ok(())
}

fn fd_entry(k: &Kernel, fd: Fd, origin: Origin) -> SysResult<crate::FdEntry> {
    let owner = caller_pid(origin).unwrap_or(0);
    match k.fds.get(&fd) {
        Some(e) if e.owner == owner => Ok(e.clone()),
        Some(_) => Err(SysError::new(
            Errno::Ebadf,
            "fd appartient à un autre appelant",
        )),
        None => Err(SysError::new(Errno::Ebadf, "fd invalide")),
    }
}

fn sc_fs_open(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "path requis"))?;
    let normalized = crate::vfs::normalize(path)?;
    let write = args.get("write").and_then(Value::as_bool).unwrap_or(false);
    let create = args.get("create").and_then(Value::as_bool).unwrap_or(false);
    let truncate = args
        .get("truncate")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let exclusive = args
        .get("exclusive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // write / create / truncate sont des mutations → fs.write + protection /system (§5.1).
    let mutates = write || create || truncate;
    let ctx = ctx_of(k, origin);
    if mutates {
        ctx.require(Capability::FsWrite)?;
        ensure_not_system_for_task(&ctx, &normalized)?;
    } else {
        ctx.require(Capability::FsRead)?;
    }
    let now = k.wall();
    if !k.vfs.exists(&normalized) {
        if !create {
            return Err(SysError::new(
                Errno::Enoent,
                format!("chemin inconnu: {normalized}"),
            ));
        }
        // O_CREAT : crée le fichier vide (le dossier parent doit exister).
        k.vfs.touch(&normalized, now)?;
        k.mark_dirty();
        emit_fs_changed(k, &normalized, "created", None);
    } else {
        if exclusive {
            return Err(SysError::new(
                Errno::Eexist,
                "exclusive : le chemin existe déjà",
            ));
        }
        if k.vfs.is_dir(&normalized) {
            return Err(SysError::new(Errno::Eisdir, "ouverture d'un dossier"));
        }
        if truncate {
            k.vfs.truncate(&normalized, now)?;
            k.mark_dirty();
            emit_fs_changed(k, &normalized, "modified", None);
        }
    }
    let fd = k.alloc_fd();
    k.fds.insert(
        fd,
        crate::FdEntry {
            owner: caller_pid(origin).unwrap_or(0),
            path: normalized.clone(),
            read: true,
            write,
        },
    );
    let size = k.vfs.stat(&normalized)?.size;
    Ok(json!({ "fd": fd, "size": size }))
}

fn sc_fs_read(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let fd = args
        .get("fd")
        .and_then(Value::as_u64)
        .ok_or_else(|| SysError::new(Errno::Einval, "fd requis"))? as Fd;
    let entry = fd_entry(k, fd, origin)?;
    if !entry.read {
        return Err(SysError::new(Errno::Ebadf, "fd non ouvert en lecture"));
    }
    ctx_of(k, origin).require(Capability::FsRead)?;
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0);
    let max = args.get("max").and_then(Value::as_u64).unwrap_or(65536);
    if max > 65536 {
        return Err(SysError::new(Errno::E2big, "max > 65536"));
    }
    let (data, eof) = k.vfs.read(&entry.path, offset, max)?;
    Ok(json!({ "data_b64": crate::base64_encode(&data), "eof": eof, "bytes": data.len() }))
}

fn sc_fs_write(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let fd = args
        .get("fd")
        .and_then(Value::as_u64)
        .ok_or_else(|| SysError::new(Errno::Einval, "fd requis"))? as Fd;
    let entry = fd_entry(k, fd, origin)?;
    if !entry.write {
        return Err(SysError::new(Errno::Ebadf, "fd non ouvert en écriture"));
    }
    ctx_of(k, origin).require(Capability::FsWrite)?;
    let data_b64 = args
        .get("data_b64")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "data_b64 requis"))?;
    let data = crate::base64_decode(data_b64)
        .ok_or_else(|| SysError::new(Errno::Eproto, "data_b64 invalide"))?;
    let now = k.wall();
    let written = k.vfs.write(
        &entry.path,
        &data,
        k.limits.max_file_bytes,
        k.limits.max_vfs_bytes,
        now,
    )?;
    k.mark_dirty();
    emit_fs_changed(k, &entry.path, "modified", None);
    Ok(json!({ "written": written }))
}

fn sc_fs_close(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let fd = args
        .get("fd")
        .and_then(Value::as_u64)
        .ok_or_else(|| SysError::new(Errno::Einval, "fd requis"))? as Fd;
    let owner = caller_pid(origin).unwrap_or(0);
    match k.fds.get(&fd) {
        Some(e) if e.owner == owner => {
            k.fds.remove(&fd);
            Ok(json!({}))
        }
        _ => Err(SysError::new(Errno::Ebadf, "fd invalide")),
    }
}

fn sc_fs_stat(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    ctx_of(k, origin).require(Capability::FsRead)?;
    let path = if let Some(fd) = args.get("fd") {
        let fd = fd
            .as_u64()
            .ok_or_else(|| SysError::new(Errno::Einval, "fd invalide"))? as Fd;
        fd_entry(k, fd, origin)?.path
    } else {
        let p = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| SysError::new(Errno::Einval, "path requis"))?;
        crate::vfs::normalize(p)?
    };
    let stat = k.vfs.stat(&path)?;
    serde_json::to_value(stat).map_err(|_| SysError::new(Errno::Eio, "sérialisation"))
}

fn sc_fs_list(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    ctx_of(k, origin).require(Capability::FsRead)?;
    let p = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "path requis"))?;
    let path = crate::vfs::normalize(p)?;
    let (entries, truncated) = k.vfs.list(&path)?;
    Ok(json!({ "entries": entries, "truncated": truncated }))
}

fn sc_fs_mkdir(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let ctx = ctx_of(k, origin);
    ctx.require(Capability::FsAdmin)?;
    let p = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "path requis"))?;
    let path = crate::vfs::normalize(p)?;
    ensure_not_system_for_task(&ctx, &path)?;
    let recursive = args
        .get("recursive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let now = k.wall();
    let created = k.vfs.mkdir(&path, recursive, now)?;
    k.mark_dirty();
    emit_fs_changed(k, &path, "created", None);
    Ok(json!({ "created": created }))
}

fn sc_fs_rm(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let ctx = ctx_of(k, origin);
    ctx.require(Capability::FsAdmin)?;
    let p = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "path requis"))?;
    let path = crate::vfs::normalize(p)?;
    ensure_not_system_for_task(&ctx, &path)?;
    let recursive = args
        .get("recursive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let in_use = k
        .fds
        .values()
        .any(|e| e.path == path || e.path.starts_with(&format!("{path}/")));
    if in_use {
        return Err(SysError::new(Errno::Ebusy, "chemin avec fichiers ouverts"));
    }
    let removed = k.vfs.rm(&path, recursive)?;
    k.mark_dirty();
    emit_fs_changed(k, &path, "deleted", None);
    Ok(json!({ "removed": removed }))
}

fn sc_fs_rename(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let ctx = ctx_of(k, origin);
    ctx.require(Capability::FsAdmin)?;
    let from_p = args
        .get("from")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "from requis"))?;
    let to_p = args
        .get("to")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "to requis"))?;
    let from = crate::vfs::normalize(from_p)?;
    let to = crate::vfs::normalize(to_p)?;
    ensure_not_system_for_task(&ctx, &from)?;
    ensure_not_system_for_task(&ctx, &to)?;
    let now = k.wall();
    k.vfs.rename(&from, &to, now)?;
    k.mark_dirty();
    emit_fs_changed(k, &to, "renamed", Some(&from));
    Ok(json!({}))
}

fn sc_fs_watch(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let prefix = args
        .get("prefix")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "prefix requis"))?;
    let normalized = crate::vfs::normalize(prefix)?;
    let (to_host, target_pid) = match origin {
        Origin::Host => (true, 0),
        Origin::Task(pid) => (false, pid),
    };
    let sub = k.bus_subscribe(topic::FS_CHANGED, to_host, target_pid, Some(normalized))?;
    Ok(json!({ "sub": sub }))
}

fn sc_fs_sync(k: &mut Kernel) -> SysResult<Value> {
    k.force_sync = true;
    let autosync: Vec<Pid> = k
        .tasks
        .iter()
        .filter(|(_, t)| t.kind == "fs.autosync" && t.state == sys_api::TaskState::Blocked)
        .map(|(p, _)| *p)
        .collect();
    for pid in autosync {
        k.unblock(pid);
    }
    Ok(json!({ "scheduled": true, "generation": k.generation() }))
}

// ---- groupe 0x40 : système ----

fn sc_sys_stats(k: &Kernel) -> SysResult<Value> {
    let mem_bytes = k.vfs.total_bytes
        + (k.tasks.len() as u64) * 1024
        + k.channels
            .values()
            .map(|c| c.capacity as u64 * 256)
            .sum::<u64>()
        + 65_536;
    Ok(json!({
        "tasks": k.tasks.len(),
        "fds": k.fds.len(),
        "channels": k.channels.len(),
        "mem_bytes": mem_bytes,
        "vfs_bytes": k.vfs.total_bytes,
        "vfs_files": k.vfs.file_count(),
        "tick_p95_us": k.tick_p95_us(),
        "dirty": k.is_dirty(),
        "last_sync_generation": k.last_sync_generation,
    }))
}

fn sc_sys_log(k: &mut Kernel, args: Value) -> SysResult<Value> {
    let level = args.get("level").and_then(Value::as_str).unwrap_or("info");
    let target = args
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or("kernel");
    let message = args
        .get("message")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "message requis"))?;
    if message.len() > 1024 {
        return Err(SysError::new(Errno::E2big, "message > 1024 octets"));
    }
    k.log_emit(level, target, message);
    Ok(json!({}))
}

fn sc_sys_random(k: &mut Kernel, args: Value) -> SysResult<Value> {
    let len = args
        .get("len")
        .and_then(Value::as_u64)
        .ok_or_else(|| SysError::new(Errno::Einval, "len requis"))?;
    if !(1..=64).contains(&len) {
        return Err(SysError::new(Errno::Einval, "len hors 1..64"));
    }
    let bytes = k.random_bytes(len as usize);
    Ok(json!({ "data_b64": crate::base64_encode(&bytes) }))
}

// ---- groupe 0x50 : agent (délégation backend, §5.8–5.9 = t_0418cf73) ----

/// Délègue aux méthodes du backend d'agent en évitant le double emprunt de `k`
/// (le backend est retiré pendant l'appel, puis remis). Sans backend : `ENOTSUP`.
fn with_agent<F, R>(k: &mut Kernel, f: F) -> SysResult<R>
where
    F: FnOnce(&mut dyn crate::agent::AgentBackend, &mut Kernel) -> SysResult<R>,
{
    match k.agent.take() {
        Some(mut backend) => {
            let r = f(backend.as_mut(), k);
            k.agent = Some(backend);
            r
        }
        None => Err(SysError::new(Errno::Enotsup, "agent-runtime non agrégé")),
    }
}

fn sc_agent_configure(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    expect_host(origin)?;
    with_agent(k, move |b, k| b.configure(k, args))
}

fn sc_agent_send(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    expect_host(origin)?;
    let session = args
        .get("session")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "session requise"))?
        .to_string();
    let text = args
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "text requis"))?
        .to_string();
    with_agent(k, move |b, k| b.send(k, &session, &text))
}

fn sc_agent_cancel(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    expect_host(origin)?;
    let session = args
        .get("session")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "session requise"))?
        .to_string();
    with_agent(k, move |b, k| b.cancel(k, &session))
}

fn sc_agent_confirm(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    expect_host(origin)?;
    let call_id = args
        .get("call_id")
        .and_then(Value::as_u64)
        .ok_or_else(|| SysError::new(Errno::Einval, "call_id requis"))?;
    let approved = args
        .get("approved")
        .and_then(Value::as_bool)
        .ok_or_else(|| SysError::new(Errno::Einval, "approved requis"))?;
    with_agent(k, move |b, k| b.confirm(k, call_id, approved))
}

fn sc_agent_state(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    expect_host(origin)?;
    let session = args
        .get("session")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "session requise"))?
        .to_string();
    match k.agent.take() {
        Some(mut b) => {
            let r = b.state(k, &session);
            k.agent = Some(b);
            r
        }
        None => Ok(json!({ "state": "idle" })),
    }
}

fn sc_agent_audit(k: &mut Kernel, args: Value) -> SysResult<Value> {
    let limit = args.get("limit").and_then(Value::as_u64).map(|v| v as u32);
    let since_seq = args.get("since_seq").and_then(Value::as_u64);
    match k.agent.take() {
        Some(mut b) => {
            let r = b.audit(k, limit, since_seq);
            k.agent = Some(b);
            r
        }
        None => Ok(json!({ "entries": [] })),
    }
}

// ---- groupe 0x60 : CLI ----

fn sc_term_exec(k: &mut Kernel, args: Value, origin: Origin) -> SysResult<Value> {
    let ctx = ctx_of(k, origin);
    ctx.require(Capability::TermExec)?;
    let line = args
        .get("line")
        .and_then(Value::as_str)
        .ok_or_else(|| SysError::new(Errno::Einval, "line requise"))?;
    if line.len() > 4096 {
        return Err(SysError::new(Errno::E2big, "line > 4 Kio"));
    }
    let cwd_arg = args.get("cwd").and_then(Value::as_str);
    crate::cli::exec(k, line, cwd_arg, &ctx)
}
