//! # kernel — micro-noyau webos (§4.3)
//!
//! Ordonnancement coopératif mono-thread, IPC (channels + bus), VFS, CLI,
//! persistance write-behind. **Portable hors navigateur** : toute la logique
//! est testée en natif via `MockHost` (feature `mock-host`). Le noyau ne lit
//! jamais l'horloge ni le hasard plateforme (§5.0.6) : le temps arrive par
//! `tick(now_ms)`, le hasard par `seed_b64` au boot.
//!
//! L'ABI L0 est exposée par `webos-wasm` (cdylib) ; ce crate implémente la
//! logique derrière. En cas de divergence avec ARCHITECTURE.md §5, **§5 gagne**.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod agent;
pub mod bus;
pub mod cli;
pub mod crc32;
pub mod ipc;
pub mod persist;
pub mod prng;
pub mod reply;
pub mod scheduler;
pub mod syscalls;
pub mod vfs;

#[cfg(feature = "mock-host")]
pub mod mock;

use std::collections::{HashMap, VecDeque};

use serde_json::{json, Value};
use sys_api::{
    topic, BootConfig, BootError, BootReport, BootWarning, Capability, ChannelId, Envelope, Errno,
    Fd, HostCallId, HostEffect, HostOp, Limits, Pid, SubId, SysError, SysResult, TaskState,
};

pub use agent::AgentBackend;
pub use ipc::Channel;
pub use prng::Prng;
pub use scheduler::{BlockReason, Task};
pub use vfs::{Ctx, Vfs};

/// Quantum nominal d'une tâche (µs) — comptage `cpu_us` (§5.6 : turns × 5000).
pub const QUANTUM_US: u64 = 5_000;
/// Budget nominal de travail par tick (µs, §4.3). Avec un quantum de 5000 µs,
/// un tick sert **un** quantum (lecture littérale ; interprétation D1, signalée
/// au propriétaire §5 sur t_793e468b).
pub const TICK_BUDGET_US: u64 = 8_000;
/// Coût de travail nominal par quantum servi, pour l'estimation `tick_p95_us`
/// (le noyau n'a pas d'horloge ; la mesure réelle de tick() est hôte, §4.3).
pub const STEP_US: u64 = 100;
/// Fenêtre glissante pour le P95 de tick.
pub const P95_WINDOW: usize = 64;

/// Un hostcall en attente de résultat hôte.
#[derive(Debug, Clone)]
pub struct PendingHostCall {
    /// Opération demandée.
    pub op: HostOp,
    /// Tête appelante (si émis pour une tâche).
    pub task: Option<Pid>,
    /// Uptime à l'émission (pour `duration_ms`).
    pub emitted_uptime: u64,
    /// Streaming (`http.fetch` avec `stream:true`).
    pub streaming: bool,
}

/// Un événement en attente de livraison (fin de tick).
#[derive(Debug, Clone)]
pub struct PendingEvent {
    /// Abonnement destinataire.
    pub sub_id: SubId,
    /// Livrer à l'hôte (outbox) plutôt qu'à une tâche.
    pub to_host: bool,
    /// Tâche destinataire (si `!to_host`).
    pub target_pid: Pid,
    /// Topic.
    pub topic: String,
    /// Charge utile.
    pub payload: Value,
    /// Uptime de l'émission.
    pub ts_ms: u64,
}

/// Le noyau webos.
pub struct Kernel {
    // ---- boot ----
    booted: bool,
    boot_ms: u64,
    #[allow(dead_code)]
    tz_offset_min: i32,
    pub(crate) limits: Limits,
    read_only: bool,
    // ---- temps ----
    uptime_ms: u64,
    last_tick_entry_ms: Option<u64>,
    last_served: Option<(Pid, String)>,
    tick_count: u64,
    tick_costs_us: VecDeque<u64>,
    // ---- prng ----
    prng: Prng,
    // ---- tâches ----
    pub(crate) tasks: HashMap<Pid, Task>,
    pub(crate) ready: VecDeque<Pid>,
    next_pid: Pid,
    /// Codes de sortie des tâches récoltées (pour `join` après récolte).
    pub(crate) recent_exits: HashMap<Pid, i32>,
    // ---- ipc ----
    pub(crate) channels: HashMap<ChannelId, Channel>,
    next_channel_id: ChannelId,
    // ---- bus ----
    pub(crate) subs: Vec<Subscription>,
    next_sub_id: SubId,
    // ---- vfs ----
    pub(crate) vfs: Vfs,
    pub(crate) fds: HashMap<Fd, FdEntry>,
    next_fd: Fd,
    // ---- persistance ----
    dirty: bool,
    last_mutation_uptime: u64,
    pub(crate) sync_in_flight: Option<HostCallId>,
    sync_emitted_uptime: u64,
    pub(crate) last_sync_generation: u64,
    pub(crate) force_sync: bool,
    // ---- outbox / hostcalls ----
    outbox: VecDeque<HostEffect>,
    next_seq: u64,
    pending: HashMap<HostCallId, PendingHostCall>,
    next_hostcall_id: HostCallId,
    hostcall_results: HashMap<HostCallId, Value>,
    overflow_emitted: bool,
    overflow_sent: bool,
    dropped_events: u64,
    events_pending: Vec<PendingEvent>,
    // ---- agent ----
    /// Backend `agent-runtime` (None ⇒ 0x50–0x54 renvoient ENOTSUP).
    pub agent: Option<Box<dyn AgentBackend>>,
}

/// Une entrée du descripteur de fichier (appartient à son créateur, §5.7).
#[derive(Debug, Clone)]
pub struct FdEntry {
    /// Propriétaire (`0` = hôte).
    pub owner: Pid,
    /// Chemin absolu normalisé.
    pub path: String,
    /// Ouvert en lecture.
    pub read: bool,
    /// Ouvert en écriture.
    pub write: bool,
}

/// Un abonnement au bus d'événements (§5.4).
#[derive(Debug, Clone)]
pub struct Subscription {
    /// Identifiant.
    pub id: SubId,
    /// Pattern de topic (`*` segment, `>` suffixe).
    pub pattern: String,
    /// Livrer à l'hôte (outbox).
    pub to_host: bool,
    /// Tâche destinataire (si `!to_host`).
    pub target_pid: Pid,
    /// Filtre de préfixe (fs_watch).
    pub prefix: Option<String>,
}

impl Kernel {
    /// Nouveau noyau non booté.
    #[must_use]
    pub fn new() -> Self {
        Self {
            booted: false,
            boot_ms: 0,
            tz_offset_min: 0,
            limits: Limits::default(),
            read_only: false,
            uptime_ms: 0,
            last_tick_entry_ms: None,
            last_served: None,
            tick_count: 0,
            tick_costs_us: VecDeque::new(),
            prng: Prng::from_seed(&[0u8; 16]),
            tasks: HashMap::new(),
            ready: VecDeque::new(),
            next_pid: 2, // 0 = hôte, 1 = init
            recent_exits: HashMap::new(),
            channels: HashMap::new(),
            next_channel_id: 1,
            subs: Vec::new(),
            next_sub_id: 1,
            vfs: Vfs::new(),
            fds: HashMap::new(),
            next_fd: 1,
            dirty: false,
            last_mutation_uptime: 0,
            sync_in_flight: None,
            sync_emitted_uptime: 0,
            last_sync_generation: 0,
            force_sync: false,
            outbox: VecDeque::new(),
            next_seq: 1,
            pending: HashMap::new(),
            next_hostcall_id: 1,
            hostcall_results: HashMap::new(),
            overflow_emitted: false,
            overflow_sent: false,
            dropped_events: 0,
            events_pending: Vec::new(),
            agent: None,
        }
    }

    /// Enregistre un backend d'agent (agrégation `agent-runtime`).
    pub fn set_agent_backend(&mut self, backend: Box<dyn AgentBackend>) {
        self.agent = Some(backend);
    }

    /// Le noyau est-il booté ?
    #[must_use]
    pub fn booted(&self) -> bool {
        self.booted
    }

    /// Uptime courant (ms).
    #[must_use]
    pub fn uptime(&self) -> u64 {
        self.uptime_ms
    }

    /// Horloge murale = boot_ms + uptime.
    #[must_use]
    pub fn wall(&self) -> u64 {
        self.boot_ms.saturating_add(self.uptime_ms)
    }

    // ---- ABI L0 (§5.2) ----

    /// Boot (§5.2). Retourne le BootReport JSON.
    pub fn boot(&mut self, cfg_json: &str, snapshot: Option<&[u8]>) -> String {
        if self.booted {
            let report = BootReport {
                ok: false,
                error: Some(BootError {
                    code: "ALREADY_BOOTED".into(),
                    message: "boot déjà effectué".into(),
                }),
                abi: sys_api::ABI_VERSION,
                version: env!("CARGO_PKG_VERSION").to_string(),
                restored: false,
                generation: 0,
                files: 0,
                bytes: 0,
                warnings: vec![BootWarning::AlreadyBooted],
            };
            return serde_json::to_string(&report).expect("BootReport sérialisable");
        }
        let cfg: BootConfig = match serde_json::from_str(cfg_json) {
            Ok(c) => c,
            Err(e) => {
                let report = BootReport {
                    ok: false,
                    error: Some(BootError {
                        code: "EPROTO".into(),
                        message: format!("BootConfig invalide: {e}"),
                    }),
                    abi: sys_api::ABI_VERSION,
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    restored: false,
                    generation: 0,
                    files: 0,
                    bytes: 0,
                    warnings: vec![],
                };
                return serde_json::to_string(&report).expect("sérialisable");
            }
        };
        if cfg.abi != sys_api::ABI_VERSION {
            let report = BootReport {
                ok: false,
                error: Some(BootError {
                    code: "ABI_MISMATCH".into(),
                    message: format!("ABI {} non supportée", cfg.abi),
                }),
                abi: sys_api::ABI_VERSION,
                version: env!("CARGO_PKG_VERSION").to_string(),
                restored: false,
                generation: 0,
                files: 0,
                bytes: 0,
                warnings: vec![],
            };
            return serde_json::to_string(&report).expect("sérialisable");
        }

        self.boot_ms = cfg.boot_ms;
        self.tz_offset_min = cfg.tz_offset_min;
        self.read_only = cfg.read_only.unwrap_or(false);
        self.uptime_ms = 0;
        self.last_tick_entry_ms = None;

        // PRNG depuis la graine.
        let seed = base64_decode(&cfg.seed_b64).unwrap_or_default();
        self.prng = Prng::from_seed(&seed);

        // Limites (bornage + warning).
        let mut warnings = Vec::new();
        self.limits = match cfg.limits {
            Some(l) => {
                let clamped = clamp_limits(l);
                if clamped != l {
                    warnings.push(BootWarning::LimitsClamped);
                }
                clamped
            }
            None => Limits::default(),
        };

        // VFS : restauration ou arborescence initiale.
        let mut restored = false;
        match snapshot {
            Some(bytes) => match persist::restore(bytes) {
                Ok(v) => {
                    self.vfs = v;
                    restored = true;
                }
                Err(persist::Reason::Checksum) => {
                    warnings.push(BootWarning::SnapshotChecksumMismatch)
                }
                Err(persist::Reason::Abi) => warnings.push(BootWarning::SnapshotAbiMismatch),
                Err(persist::Reason::Malformed) => {
                    warnings.push(BootWarning::SnapshotChecksumMismatch)
                }
            },
            None => warnings.push(BootWarning::SnapshotMissing),
        }
        if self.read_only {
            warnings.push(BootWarning::ReadOnlyOtherTab);
        }
        // /tmp vidé au boot (après restauration).
        self.vfs.clear_tmp();
        if !restored {
            self.vfs.ensure_tree(cfg.boot_ms);
        } else {
            // s'assurer que les dossiers standard existent (sans génération)
            self.vfs.ensure_tree(cfg.boot_ms);
        }

        // Tâches système : init (publie sys.ready puis s'arrête) + autosync.
        self.spawn_internal("init", "init", vec![]);
        self.spawn_internal("fs.autosync", "fs.autosync", vec![]);

        self.booted = true;
        let report = BootReport {
            ok: true,
            error: None,
            abi: sys_api::ABI_VERSION,
            version: env!("CARGO_PKG_VERSION").to_string(),
            restored,
            generation: self.vfs.generation,
            files: self.vfs.file_count(),
            bytes: self.vfs.total_bytes,
            warnings,
        };
        serde_json::to_string(&report).expect("BootReport sérialisable")
    }

    /// Avance le noyau d'un tick (§5.6). `now_ms` = horloge murale hôte.
    pub fn tick(&mut self, now_ms: u64) {
        if !self.booted {
            return;
        }
        // Watchdog : delta entre deux entrées de tick > 50 ms (§5.4).
        if let Some(last) = self.last_tick_entry_ms {
            if now_ms.saturating_sub(last) > 50 {
                let (pid, name) = self.last_served.clone().unwrap_or((0, "hôte".to_string()));
                self.queue_event(
                    0,
                    topic::SYS_WATCHDOG,
                    json!({ "tick_ms": now_ms.saturating_sub(last), "pid": pid, "name": name }),
                );
            }
        }
        self.last_tick_entry_ms = Some(now_ms);

        // Uptime monotone (§5.0.6) : max(uptime_précédent, now_ms - boot_ms).
        let candidate = now_ms.saturating_sub(self.boot_ms);
        if candidate > self.uptime_ms {
            self.uptime_ms = candidate;
        }

        // Réveil des tâches en sommeil / timeout écoulé.
        self.wake_sleepers();

        // Service des quanta (round-robin FIFO, budget nominal).
        let mut budget = TICK_BUDGET_US;
        let mut served = 0u64;
        while !self.ready.is_empty() && budget >= QUANTUM_US {
            let Some(pid) = self.ready.pop_front() else {
                break;
            };
            let Some(task) = self.tasks.get_mut(&pid) else {
                continue;
            };
            if task.state != TaskState::Ready {
                continue;
            }
            task.state = TaskState::Running;
            self.last_served = Some((pid, task.name.clone()));
            self.run_quantum(pid);
            budget = budget.saturating_sub(QUANTUM_US);
            served += 1;
        }

        // Récolte des zombies (> 1 tick, §5.6).
        self.reap_zombies();

        // Livraison des événements en attente (fin de tick).
        self.flush_events();

        // Estimation nominale du coût du tick (pas d'horloge interne).
        self.tick_count += 1;
        self.tick_costs_us.push_back(served.saturating_mul(STEP_US));
        if self.tick_costs_us.len() > P95_WINDOW {
            self.tick_costs_us.pop_front();
        }
    }

    /// Appel système (origine hôte, §5.0.7). Retourne le SysReply JSON.
    pub fn syscall(&mut self, nr: u32, args_json: &str) -> String {
        if !self.booted {
            return reply::err(&SysError::new(Errno::Enosys, "noyau non booté"));
        }
        let args: Value = match serde_json::from_str(args_json) {
            Ok(v) => v,
            Err(_) => return reply::err(&SysError::new(Errno::Einval, "args JSON invalide")),
        };
        match self.dispatch(nr, args, Origin::Host) {
            Ok(data) => reply::ok(data),
            Err(e) => reply::err(&e),
        }
    }

    /// Vide l'outbox (§5.2). Retourne HostEffect[] JSON.
    pub fn poll_outbox(&mut self) -> String {
        let drained: Vec<HostEffect> = self.outbox.drain(..).collect();
        serde_json::to_string(&drained).unwrap_or_else(|_| "[]".into())
    }

    /// Termine un hostcall (§5.2). `result_json` = HostResult JSON.
    pub fn complete_hostcall(&mut self, call_id: HostCallId, result_json: &str) {
        let Some(pending) = self.pending.remove(&call_id) else {
            self.queue_event(
                0,
                "log.warn",
                json!({ "target": "kernel", "message": format!("hostcall inconnu: {call_id}") }),
            );
            return;
        };
        let result: Value = match serde_json::from_str(result_json) {
            Ok(v) => v,
            Err(_) => {
                self.complete_with_error(&pending, call_id, "EPROTO", "réponse hôte malformée");
                return;
            }
        };
        if let Some(err) = result.get("error") {
            let code = err.get("code").and_then(Value::as_str).unwrap_or("EIO");
            let msg = err.get("message").and_then(Value::as_str).unwrap_or("");
            self.complete_with_error(&pending, call_id, code, msg);
            return;
        }
        // Succès.
        self.hostcall_results.insert(call_id, result.clone());
        match pending.op {
            HostOp::StorageWrite => {
                self.sync_in_flight = None;
                let bytes = result.get("bytes").and_then(Value::as_u64).unwrap_or(0);
                let duration_ms = self.uptime_ms.saturating_sub(pending.emitted_uptime);
                self.queue_event(
                    0,
                    topic::FS_SYNCED,
                    json!({ "generation": self.vfs.generation, "bytes": bytes, "duration_ms": duration_ms }),
                );
                self.wake_hostcall_waiter(call_id);
            }
            HostOp::LogEmit => {
                self.wake_hostcall_waiter(call_id);
            }
            _ => {
                // http.fetch / storage.* : routed au backend d'agent le cas échéant.
                if let Some(mut b) = self.agent.take() {
                    b.on_hostcall_complete(self, call_id, result);
                    self.agent = Some(b);
                }
                self.wake_hostcall_waiter(call_id);
            }
        }
    }

    /// Progression d'un hostcall de streaming (§5.2).
    pub fn progress_hostcall(&mut self, call_id: HostCallId, progress_json: &str) {
        let Some(pending) = self.pending.get(&call_id) else {
            return;
        };
        if !pending.streaming {
            return; // invalide hors streaming
        }
        let Ok(v) = serde_json::from_str::<Value>(progress_json) else {
            return;
        };
        let Some(chunk) = v.get("chunk_b64").and_then(Value::as_str) else {
            return;
        };
        if let Some(mut b) = self.agent.take() {
            b.on_hostcall_progress(self, call_id, chunk);
            self.agent = Some(b);
        }
    }

    /// Sérialise l'état complet (§5.2). ≤ 12 Mio en v1 (quotas VFS le garantissent).
    pub fn snapshot(&mut self) -> Vec<u8> {
        persist::build(&self.vfs).unwrap_or_default()
    }

    // ---- dispatch ----

    /// Dispatche un syscall vers son handler.
    pub fn dispatch(&mut self, nr: u32, args: Value, origin: Origin) -> SysResult<Value> {
        syscalls::dispatch(self, nr, args, origin)
    }

    // ---- outbox / hostcalls (utilitaires internes) ----

    /// Émet un hostcall vers l'outbox ; retourne son identifiant (implémente
    /// `Host::issue_hostcall`).
    pub fn issue(&mut self, op: HostOp, args: Value) -> HostCallId {
        let id = self.next_hostcall_id;
        self.next_hostcall_id += 1;
        let streaming =
            op == HostOp::HttpFetch && args.get("stream").and_then(Value::as_bool).unwrap_or(false);
        let eff = HostEffect {
            seq: self.next_seq,
            effect_type: "hostcall".into(),
            call_id: Some(id),
            op: Some(op.as_str().to_string()),
            args: Some(args),
            sub_id: None,
            topic: None,
            payload: None,
            ts_ms: None,
        };
        self.next_seq += 1;
        self.outbox.push_back(eff);
        self.pending.insert(
            id,
            PendingHostCall {
                op,
                task: None,
                emitted_uptime: self.uptime_ms,
                streaming,
            },
        );
        id
    }

    /// Queue un événement (livré en fin de tick). `sub_id = 0` = broadcast hôte.
    pub fn queue_event(&mut self, sub_id: SubId, topic_name: &str, payload: Value) {
        self.events_pending.push(PendingEvent {
            sub_id,
            to_host: true,
            target_pid: 0,
            topic: topic_name.to_string(),
            payload,
            ts_ms: self.uptime_ms,
        });
    }

    /// Événement émis par `agent-runtime` (topics `agent.*`, §5.4/§5.9) :
    /// livré aux abonnés correspondants (`sink="host"` ou `"task"`), même
    /// sémantique que `bus_publish` (pas de broadcast implicite). Le topic est
    /// validé (`agent.*` uniquement, pour ne pas contourner les topics réservés).
    pub fn agent_event(&mut self, topic_name: &str, payload: Value) -> SysResult<()> {
        if !topic_name.starts_with("agent.") {
            return Err(SysError::new(
                Errno::Einval,
                "agent_event : topic agent.* attendu",
            ));
        }
        self.bus_publish(topic_name, payload)
    }

    /// Canal d'audit interne (§5.7.2, §5.8.4) : append d'une ligne JSONL dans
    /// `/var/log/agent/audit.jsonl` **sans passer par `fs_write`** (le chemin
    /// reste protégé pour tous les autres appelants). Rotation : 500 entrées
    /// max → conservation des 250 dernières. Marque le VFS `dirty` (persisté).
    pub fn audit_append(&mut self, line: &str) -> SysResult<()> {
        const PATH: &str = "/var/log/agent/audit.jsonl";
        const MAX_LINES: usize = 500;
        const KEEP_LINES: usize = 250;
        let now = self.wall();
        let Some(f) = self.vfs.files.get(PATH) else {
            return Err(SysError::new(Errno::Enoent, "journal d'audit absent"));
        };
        let old_len = f.data.len();
        let mut data = f.data.clone();
        if !data.is_empty() && !data.ends_with(b"\n") {
            data.push(b'\n');
        }
        data.extend_from_slice(line.as_bytes());
        data.push(b'\n');
        let line_count = data.iter().filter(|b| **b == b'\n').count();
        if line_count > MAX_LINES {
            let mut lines: Vec<&[u8]> = data.split(|b| *b == b'\n').collect();
            if lines.last().is_some_and(|l| l.is_empty()) {
                lines.pop();
            }
            let keep = &lines[lines.len().saturating_sub(KEEP_LINES)..];
            let mut next = Vec::new();
            for l in keep {
                next.extend_from_slice(l);
                next.push(b'\n');
            }
            data = next;
        }
        let new_len = data.len();
        if let Some(f) = self.vfs.files.get_mut(PATH) {
            f.data = data;
            f.modified_ms = now;
        }
        self.vfs.total_bytes = self.vfs.total_bytes.saturating_sub(old_len as u64) + new_len as u64;
        self.mark_dirty();
        Ok(())
    }

    /// Lecture du journal d'audit (lignes JSONL, sans les lignes vides).
    #[must_use]
    pub fn audit_lines(&self) -> Vec<String> {
        self.vfs
            .files
            .get("/var/log/agent/audit.jsonl")
            .map(|f| {
                String::from_utf8_lossy(&f.data)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Pousse un hostcall de log (utilitaire interne).
    pub fn log_emit(&mut self, level: &str, target: &str, message: &str) {
        self.issue(
            HostOp::LogEmit,
            json!({ "level": level, "target": target, "message": message }),
        );
    }

    fn complete_with_error(
        &mut self,
        pending: &PendingHostCall,
        call_id: HostCallId,
        code: &str,
        msg: &str,
    ) {
        match pending.op {
            HostOp::StorageWrite => {
                self.sync_in_flight = None;
                self.queue_event(
                    0,
                    topic::FS_ERROR,
                    json!({ "op": "storage.write", "path": "snapshot", "code": code, "message": msg }),
                );
                // dirty reste true ⇒ nouvelle tentative au prochain cycle autosync.
            }
            _ => {
                self.queue_event(
                    0,
                    topic::FS_ERROR,
                    json!({ "op": pending.op.as_str(), "code": code, "message": msg }),
                );
            }
        }
        // Un échec de `http.fetch` doit être notifié à agent-runtime (EIO/CORS,
        // ETIMEDOUT : §5.3) — sinon le provider attendrait indéfiniment.
        if pending.op == HostOp::HttpFetch {
            if let Some(mut b) = self.agent.take() {
                b.on_hostcall_complete(
                    self,
                    call_id,
                    json!({ "error": { "code": code, "message": msg } }),
                );
                self.agent = Some(b);
            }
        }
        let _ = call_id;
        self.wake_hostcall_waiter(call_id);
    }

    /// Réveille la tâche bloquée sur un hostcall.
    fn wake_hostcall_waiter(&mut self, call_id: HostCallId) {
        let waiter = self
            .tasks
            .iter()
            .find(|(_, t)| matches!(&t.blocked, Some(BlockReason::HostCall(c)) if *c == call_id))
            .map(|(pid, _)| *pid);
        if let Some(pid) = waiter {
            self.unblock(pid);
        }
    }

    /// Réveille les tâches en sommeil dont l'échéance est passée.
    fn wake_sleepers(&mut self) {
        let now = self.uptime_ms;
        let mut wake = Vec::new();
        for (pid, t) in self.tasks.iter() {
            if let Some(BlockReason::Sleep(deadline)) = t.blocked {
                if t.state == TaskState::Blocked && deadline <= now {
                    wake.push(*pid);
                }
            }
            if let Some(BlockReason::ChannelEmpty(_, Some(deadline))) = t.blocked {
                if t.state == TaskState::Blocked && deadline <= now {
                    // timeout : la tâche reprendra et verra ETIMEDOUT
                    wake.push(*pid);
                }
            }
        }
        for pid in wake {
            self.unblock(pid);
        }
    }

    /// Passe une tâche de Blocked à Ready (remontrée en queue).
    pub(crate) fn unblock(&mut self, pid: Pid) {
        if let Some(t) = self.tasks.get_mut(&pid) {
            if t.state == TaskState::Blocked {
                t.state = TaskState::Ready;
                t.blocked = None;
                self.ready.push_back(pid);
            }
        }
    }

    /// Livraison des événements en attente (fin de tick).
    fn flush_events(&mut self) {
        let events = std::mem::take(&mut self.events_pending);
        for ev in events {
            if ev.to_host {
                self.push_event(ev.sub_id, &ev.topic, ev.payload, ev.ts_ms);
            } else {
                self.deliver_to_inbox(ev.target_pid, &ev.topic, ev.payload, ev.ts_ms);
            }
        }
        // Sentinel d'overflow (une seule fois, §5.2 règle 3).
        if self.overflow_emitted && !self.overflow_sent {
            self.overflow_sent = true;
            let eff = HostEffect {
                seq: self.next_seq,
                effect_type: "event".into(),
                call_id: None,
                op: None,
                args: None,
                sub_id: Some(0),
                topic: Some(topic::SYS_OVERFLOW.to_string()),
                payload: Some(json!({ "dropped_events": self.dropped_events })),
                ts_ms: Some(self.uptime_ms),
            };
            self.next_seq += 1;
            self.outbox.push_back(eff);
        }
    }

    /// Pousse un événement hôte dans l'outbox (avec cap 512, §5.2 règle 3).
    fn push_event(&mut self, sub_id: SubId, topic_name: &str, payload: Value, ts_ms: u64) {
        if self.outbox.len() >= sys_api::OUTBOX_MAX_ENTRIES {
            self.dropped_events += 1;
            self.overflow_emitted = true;
            return;
        }
        let eff = HostEffect {
            seq: self.next_seq,
            effect_type: "event".into(),
            call_id: None,
            op: None,
            args: None,
            sub_id: Some(sub_id),
            topic: Some(topic_name.to_string()),
            payload: Some(payload),
            ts_ms: Some(ts_ms),
        };
        self.next_seq += 1;
        self.outbox.push_back(eff);
    }

    /// Livre un événement à l'inbox d'une tâche (enveloppe kind="event").
    pub(crate) fn deliver_to_inbox(
        &mut self,
        pid: Pid,
        topic_name: &str,
        payload: Value,
        ts_ms: u64,
    ) {
        let Some(task) = self.tasks.get(&pid) else {
            return;
        };
        let inbox = task.inbox;
        let env = Envelope {
            from: 0,
            to: pid,
            kind: "event".into(),
            payload: json!({ "topic": topic_name, "data": payload, "ts_ms": ts_ms }),
            reply_to: None,
        };
        if let Some(ch) = self.channels.get_mut(&inbox) {
            if !ch.closed && ch.queue.len() < ch.capacity {
                ch.queue.push_back(env);
            }
            // abonnés lents : at-most-once, pas de buffer (§5.4) → drop
        }
        // réveille une tâche bloquée en réception sur cet inbox
        self.wake_channel_message_waiters(inbox);
    }

    /// Marque le VFS modifié (write-behind, §5.7.5).
    pub(crate) fn mark_dirty(&mut self) {
        self.dirty = true;
        self.last_mutation_uptime = self.uptime_ms;
    }

    /// Alloue un pid monotone.
    pub(crate) fn alloc_pid(&mut self) -> Pid {
        let pid = self.next_pid;
        self.next_pid += 1;
        pid
    }

    /// Alloue un fd monotone.
    pub(crate) fn alloc_fd(&mut self) -> Fd {
        let fd = self.next_fd;
        self.next_fd += 1;
        fd
    }

    /// Récolte immédiate d'une tâche (join).
    pub(crate) fn reap_pid(&mut self, pid: Pid) {
        self.tasks.remove(&pid);
        self.ready.retain(|p| *p != pid);
    }

    /// Octets pseudo-aléatoires (PRNG déterministe, §5.0.6).
    pub(crate) fn random_bytes(&mut self, n: usize) -> Vec<u8> {
        let mut out = vec![0u8; n];
        self.prng.fill(&mut out);
        out
    }

    /// Le VFS est-il modifié depuis le dernier snapshot ?
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Génération VFS courante.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.vfs.generation
    }

    /// P95 nominal du coût de tick (estimation, µs).
    #[must_use]
    pub fn tick_p95_us(&self) -> u64 {
        if self.tick_costs_us.is_empty() {
            return 0;
        }
        let mut v: Vec<u64> = self.tick_costs_us.iter().copied().collect();
        v.sort_unstable();
        let idx = ((v.len() as f64) * 0.95).ceil() as usize;
        v[idx.min(v.len() - 1)]
    }

    /// Contexte d'appel hôte.
    #[must_use]
    pub fn host_ctx(&self) -> Ctx {
        Ctx::host()
    }

    /// Contexte d'appel d'une tâche (capacités + protection hôte).
    #[must_use]
    pub fn task_ctx(&self, pid: Pid) -> Ctx {
        match self.tasks.get(&pid) {
            Some(t) => Ctx {
                is_host: false,
                caps: t.caps.clone(),
            },
            None => Ctx {
                is_host: false,
                caps: vec![],
            },
        }
    }

    /// Exécute un syscall pour une tâche (origine interne, ex. outils agent).
    pub fn syscall_as(&mut self, pid: Pid, nr: u32, args: Value) -> SysResult<Value> {
        self.dispatch(nr, args, Origin::Task(pid))
    }
}

/// Origine d'un appel (hôte ou tâche).
#[derive(Debug, Clone, Copy)]
pub enum Origin {
    /// Hôte.
    Host,
    /// Tâche.
    Task(Pid),
}

impl Kernel {
    /// Capacité de l'origine (hôte = toutes).
    #[must_use]
    pub fn origin_has_cap(&self, origin: Origin, cap: Capability) -> bool {
        match origin {
            Origin::Host => true,
            Origin::Task(pid) => self.tasks.get(&pid).is_some_and(|t| t.caps.contains(&cap)),
        }
    }

    /// L'origine est-elle l'hôte ?
    #[must_use]
    pub fn origin_is_host(&self, origin: Origin) -> bool {
        matches!(origin, Origin::Host)
    }
}

impl Default for Kernel {
    fn default() -> Self {
        Self::new()
    }
}

/// Implémentation du trait `Host` par le noyau (via l'outbox).
impl sys_api::Host for Kernel {
    fn issue_hostcall(&mut self, op: HostOp, args: Value) -> HostCallId {
        self.issue(op, args)
    }
    fn wall_ms(&self) -> u64 {
        self.wall()
    }
}

/// Bornage défensif des limites (warning `limits_clamped` si modifié).
fn clamp_limits(l: Limits) -> Limits {
    Limits {
        max_tasks: l.max_tasks.clamp(1, 256),
        max_vfs_bytes: l.max_vfs_bytes.clamp(64 * 1024, 64 * 1024 * 1024),
        max_file_bytes: l.max_file_bytes.clamp(4096, 4 * 1024 * 1024),
        max_mem_bytes: l.max_mem_bytes.clamp(16 * 1024 * 1024, 1024 * 1024 * 1024),
    }
}

/// Décode du base64 standard (avec padding). Retourne None si invalide.
#[must_use]
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

/// Encode du base64 standard (avec padding).
#[must_use]
pub fn base64_encode(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(data)
}
