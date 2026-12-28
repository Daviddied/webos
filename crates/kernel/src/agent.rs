//! Point d'extension `agent-runtime` (carte t_0418cf73, §5.8–5.9).
//!
//! Le noyau (`kernel`) ne connaît pas la boucle d'agent : il délègue les
//! syscalls du groupe 0x50 (`agent_configure` … `agent_state`) et le pas de
//! temps des tâches `agent.session` à un `AgentBackend` enregistré. Tant
//! qu'aucun backend n'est enregistré (crate `agent-runtime` non agrégé), les
//! syscalls 0x50–0x54 renvoient `ENOTSUP` et 0x55 renvoit une liste vide.
//!
//! **Propriété du contrat** : §5.8–5.9 appartient à `t_0418cf73`. Ce trait est
//! la surface d'agrégation minimale ; toute évolution signature passe par un
//! commentaire sur `t_793e468b` (procédure §5.11).

use serde_json::Value;
use sys_api::{Pid, SysResult};

use crate::scheduler::StepOutcome;
use crate::Kernel;

/// Backend d'agent à enregistrer dans le noyau (`Kernel::set_agent_backend`).
pub trait AgentBackend {
    /// 0x50 `agent_configure` — crée/configure une session, spawne la tâche
    /// `agent.session`. Retourne `{ ok: true, pid }`.
    fn configure(&mut self, k: &mut Kernel, args: Value) -> SysResult<Value>;

    /// 0x51 `agent_send` — dépose une enveloppe `agent.user_message` dans
    /// l'inbox de la session. Retourne `{ accepted: true }`.
    fn send(&mut self, k: &mut Kernel, session: &str, text: &str) -> SysResult<Value>;

    /// 0x52 `agent_cancel` — annule la session.
    fn cancel(&mut self, k: &mut Kernel, session: &str) -> SysResult<Value>;

    /// 0x53 `agent_confirm` — approuve/refuse un appel en attente.
    fn confirm(&mut self, k: &mut Kernel, call_id: u64, approved: bool) -> SysResult<Value>;

    /// 0x54 `agent_state` — état courant de la session.
    fn state(&mut self, k: &mut Kernel, session: &str) -> SysResult<Value>;

    /// 0x55 `agent_audit` — entrées d'audit (`{ entries: AuditEntry[] }`).
    fn audit(
        &mut self,
        k: &mut Kernel,
        limit: Option<u32>,
        since_seq: Option<u64>,
    ) -> SysResult<Value>;

    /// Pas de temps d'une tâche `agent.session` (appelé à chaque quantum). Le
    /// backend lit lui-même son inbox et décide de la suite.
    fn on_tick(&mut self, k: &mut Kernel, pid: Pid) -> StepOutcome;

    /// Hostcall complété pour une session (streaming `http.fetch` inclus).
    fn on_hostcall_complete(&mut self, k: &mut Kernel, call_id: u64, result: Value);

    /// Progression de streaming (`progress_hostcall`).
    fn on_hostcall_progress(&mut self, k: &mut Kernel, call_id: u64, chunk_b64: &str);
}
