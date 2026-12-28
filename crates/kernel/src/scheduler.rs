//! Ordonnanceur coopératif (§4.3, §5.6) : table de tâches, round-robin FIFO,
//! quanta nominaux, récolte des zombies. Pas de `std::thread`, pas d'horloge :
//! un tick sert au plus `TICK_BUDGET_US / QUANTUM_US` quanta (lecture littérale
//! du budget 8 ms / quantum 5 ms ⇒ 1 quantum par tick ; interprétation D1).

use serde_json::json;
use sys_api::{topic, Capability, Pid, TaskState};

use crate::{Kernel, QUANTUM_US};

/// Issue d'un quantum de tâche.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    /// La tâche rend la main (requeue en queue).
    Yield,
    /// La tâche se bloque (raison posée par le handler).
    Blocked,
    /// La tâche se termine avec ce code.
    Exit(i32),
}

/// Pourquoi une tâche est bloquée (§5.6).
#[derive(Debug, Clone)]
pub enum BlockReason {
    /// Sommeil jusqu'à cet uptime (ms).
    Sleep(u64),
    /// Canal plein, en attente de place (message en attente).
    ChannelFull(u32, crate::ipc::PendingSend),
    /// Canal vide, en attente de message (deadline optionnelle = timeout).
    ChannelEmpty(u32, Option<u64>),
    /// En attente d'un hostcall.
    HostCall(u64),
    /// En attente de la fin d'une tâche.
    Join(Pid),
}

/// Une tâche coopérative.
#[derive(Debug, Clone)]
pub struct Task {
    /// Identifiant.
    pub pid: Pid,
    /// Nom lisible (≤ 32 octets).
    pub name: String,
    /// Kind (registre figé §5.6).
    pub kind: String,
    /// État.
    pub state: TaskState,
    /// Parent (None si lancée par l'hôte).
    pub parent: Option<Pid>,
    /// Capacités.
    pub caps: Vec<Capability>,
    /// Quanta consommés.
    pub turns: u64,
    /// Uptime de création.
    pub created_uptime_ms: u64,
    /// Code de sortie si terminée.
    pub exit_code: Option<i32>,
    /// Canal inbox (événements + messages).
    pub inbox: u32,
    /// Raison de blocage.
    pub blocked: Option<BlockReason>,
    /// Compteur demo.counter.
    pub counter: u64,
    /// Cible demo.counter (n tours).
    pub target: u64,
    /// Marqué pour termination (kill term).
    pub kill_term: bool,
    /// Tick de passage en Zombie (récolte).
    pub zombie_since_tick: u64,
}

impl Kernel {
    /// Spawn interne (init, fs.autosync) — sans origine appelante.
    pub(crate) fn spawn_internal(&mut self, name: &str, kind: &str, caps: Vec<Capability>) -> Pid {
        let pid = self.next_pid;
        self.next_pid += 1;
        let inbox = self.create_channel(16);
        let task = Task {
            pid,
            name: name.to_string(),
            kind: kind.to_string(),
            state: TaskState::Ready,
            parent: None,
            caps,
            turns: 0,
            created_uptime_ms: self.uptime_ms,
            exit_code: None,
            inbox,
            blocked: None,
            counter: 0,
            target: 0,
            kill_term: false,
            zombie_since_tick: 0,
        };
        self.tasks.insert(pid, task);
        self.ready.push_back(pid);
        self.queue_event(
            0,
            topic::TASK_SPAWNED,
            json!({ "pid": pid, "name": name, "kind": kind, "parent": serde_json::Value::Null }),
        );
        pid
    }

    /// exécuter un quantum pour `pid` (appelé par `tick`).
    pub(crate) fn run_quantum(&mut self, pid: Pid) {
        let kind = self
            .tasks
            .get(&pid)
            .map(|t| t.kind.clone())
            .unwrap_or_default();
        let outcome = match kind.as_str() {
            "init" => self.step_init(pid),
            "fs.autosync" => self.step_autosync(pid),
            "demo.counter" => self.step_demo_counter(pid),
            "agent.session" => self.step_agent_session(pid),
            _ => StepOutcome::Exit(-1),
        };
        match outcome {
            StepOutcome::Yield => {
                if let Some(t) = self.tasks.get_mut(&pid) {
                    if t.state == TaskState::Running {
                        t.state = TaskState::Ready;
                        t.turns += 1;
                        if !self.ready.contains(&pid) {
                            self.ready.push_back(pid);
                        }
                    }
                }
            }
            StepOutcome::Blocked => {
                if let Some(t) = self.tasks.get_mut(&pid) {
                    if t.state == TaskState::Running {
                        t.state = TaskState::Blocked;
                        t.turns += 1;
                    }
                }
            }
            StepOutcome::Exit(code) => self.exit_task(pid, code),
        }
    }

    /// `init` : publie sys.ready puis s'arrête (l'arborescence est créée au boot).
    fn step_init(&mut self, _pid: Pid) -> StepOutcome {
        self.emit_kernel_event(
            topic::SYS_READY,
            json!({ "abi": sys_api::ABI_VERSION, "version": env!("CARGO_PKG_VERSION"), "generation": self.vfs.generation }),
        );
        StepOutcome::Exit(0)
    }

    /// `demo.counter` : incrémente et yield ; sort code 0 après `n` tours (§5.6).
    fn step_demo_counter(&mut self, pid: Pid) -> StepOutcome {
        let (counter, target) = {
            let t = self.tasks.get(&pid).expect("tâche présente");
            (t.counter, t.target)
        };
        let counter = counter + 1;
        if let Some(t) = self.tasks.get_mut(&pid) {
            t.counter = counter;
        }
        if counter >= target {
            StepOutcome::Exit(0)
        } else {
            StepOutcome::Yield
        }
    }

    /// `agent.session` : délègue au backend d'agent (None ⇒ exit).
    fn step_agent_session(&mut self, pid: Pid) -> StepOutcome {
        if self.agent.is_none() {
            return StepOutcome::Exit(-1);
        }
        let mut b = self.agent.take().expect(" pris ci-dessus");
        let outcome = b.on_tick(self, pid);
        self.agent = Some(b);
        outcome
    }

    /// `fs.autosync` : write-behind VFS (voir `persist`).
    fn step_autosync(&mut self, pid: Pid) -> StepOutcome {
        crate::persist::autosync_step(self, pid)
    }

    /// Termine une tâche : Zombie + task.exited + fermeture ressources + réveil joiners.
    pub(crate) fn exit_task(&mut self, pid: Pid, code: i32) {
        let (name, inbox) = {
            let Some(t) = self.tasks.get_mut(&pid) else {
                return;
            };
            if t.state == TaskState::Zombie {
                return;
            }
            t.state = TaskState::Zombie;
            t.exit_code = Some(code);
            t.turns += 1;
            t.zombie_since_tick = self.tick_count;
            t.blocked = None;
            (t.name.clone(), t.inbox)
        };
        self.ready.retain(|p| *p != pid);
        // Fd du propriétaire fermés (§5.6 kill/exit).
        self.fds.retain(|_, e| e.owner != pid);
        // Canal inbox fermé.
        if let Some(ch) = self.channels.get_mut(&inbox) {
            ch.closed = true;
        }
        self.recent_exits.insert(pid, code);
        self.emit_kernel_event(
            topic::TASK_EXITED,
            json!({ "pid": pid, "name": name, "code": code }),
        );
        // Réveil des joiners.
        let joiners: Vec<Pid> = self
            .tasks
            .iter()
            .filter(|(_, t)| matches!(&t.blocked, Some(BlockReason::Join(j)) if *j == pid))
            .map(|(p, _)| *p)
            .collect();
        for j in joiners {
            self.unblock(j);
        }
    }

    /// Récolte les zombies anciens (> 1 tick, §5.6).
    pub(crate) fn reap_zombies(&mut self) {
        let now = self.tick_count;
        let to_reap: Vec<Pid> = self
            .tasks
            .iter()
            .filter(|(_, t)| t.state == TaskState::Zombie && t.zombie_since_tick < now)
            .map(|(p, _)| *p)
            .collect();
        for pid in to_reap {
            self.tasks.remove(&pid);
            self.ready.retain(|p| *p != pid);
        }
    }

    /// Informations publiques sur une tâche.
    pub(crate) fn task_info(&self, pid: Pid) -> Option<sys_api::TaskInfo> {
        let t = self.tasks.get(&pid)?;
        Some(sys_api::TaskInfo {
            pid: t.pid,
            name: t.name.clone(),
            kind: t.kind.clone(),
            state: t.state,
            parent: t.parent,
            caps: t.caps.clone(),
            cpu_us: t.turns.saturating_mul(QUANTUM_US),
            turns: t.turns,
            created_uptime_ms: t.created_uptime_ms,
            exit_code: t.exit_code,
        })
    }

    /// Liste des tâches (Zombies inclus jusqu'à récolte, §5.6).
    pub(crate) fn task_list(&self) -> Vec<sys_api::TaskInfo> {
        let mut infos: Vec<sys_api::TaskInfo> = self
            .tasks
            .values()
            .map(|t| sys_api::TaskInfo {
                pid: t.pid,
                name: t.name.clone(),
                kind: t.kind.clone(),
                state: t.state,
                parent: t.parent,
                caps: t.caps.clone(),
                cpu_us: t.turns.saturating_mul(QUANTUM_US),
                turns: t.turns,
                created_uptime_ms: t.created_uptime_ms,
                exit_code: t.exit_code,
            })
            .collect();
        infos.sort_by_key(|i| i.pid);
        infos
    }

    /// Capacités autorisées par kind (§5.1).
    pub(crate) fn kind_caps(kind: &str) -> Vec<Capability> {
        match kind {
            "init" | "fs.autosync" | "demo.counter" => vec![],
            "agent.session" => vec![
                Capability::FsRead,
                Capability::FsWrite,
                Capability::TermExec,
                Capability::UiControl,
                Capability::NetLlm,
            ],
            _ => vec![],
        }
    }
}
