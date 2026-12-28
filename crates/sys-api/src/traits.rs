//! Traits contractuels (§3.3, §4.2) : `Host` (noyau → hôte) et `SysApi`
//! (surface ABI L0). Definis ici pour que `kernel`, `agent-runtime` et
//! `webos-wasm` partagent les memes signatures.

use crate::{HostCallId, HostOp};

/// Facette « hôte » : émission de hostcalls asynchrones + horloge murale
/// fournie (le noyau ne lit jamais l'horloge plateforme, §5.0.6).
///
/// Le `kernel` l'implémente via son outbox ; `agent-runtime` (t_0418cf73)
/// l'utilise pour `http.fetch` sans toucher au réseau directement.
pub trait Host {
    /// Émet un hostcall vers l'outbox ; retourne son identifiant.
    /// Le résultat arrive plus tard par `complete_hostcall`.
    fn issue_hostcall(&mut self, op: HostOp, args: serde_json::Value) -> HostCallId;

    /// Horloge murale courante (ms epoch) = `boot_ms + uptime_ms`.
    fn wall_ms(&self) -> u64;
}

/// Surface ABI L0 (§5.2) — tous les appels sont **synchrones** (§5.0.7) et
/// ne doivent jamais être rappelés depuis l'intérieur d'un autre export
/// (non-réentrance, §5.2 règle 2). `webos-wasm` (cdylib) l'implémente et
/// l'expose via `wasm_bindgen`.
pub trait SysApi {
    /// Version d'ABI supportée (1).
    fn abi_version(&self) -> u32;

    /// Semver du build (ex. "0.1.0").
    fn version(&self) -> &str;

    /// Initialise le noyau. `cfg_json` : BootConfig. `snapshot` : BootSnapshot
    /// binaire (WOS1) ou None. Retourne le BootReport JSON.
    fn boot(&mut self, cfg_json: &str, snapshot: Option<&[u8]>) -> String;

    /// Avance le noyau d'un quantum d'ordonnancement. `now_ms` = horloge
    /// murale (performance.timeOrigin + now).
    fn tick(&mut self, now_ms: u64);

    /// Appel système : `nr` = numéro §5.6, `args_json` = objet JSON.
    /// Retourne un SysReply JSON (`{ok:true,data}` / `{ok:false,err}`).
    fn syscall(&mut self, nr: u32, args_json: &str) -> String;

    /// Vide l'outbox dans l'ordre. Retourne HostEffect[] JSON.
    fn poll_outbox(&mut self) -> String;

    /// Termine un hostcall (résultat = HostResult JSON). Invalide si call_id
    /// inconnu (ignoré, loggué).
    fn complete_hostcall(&mut self, call_id: HostCallId, result_json: &str);

    /// Progression d'un hostcall de streaming (`http.fetch` stream:true) :
    /// `{"chunk_b64": "<octets SSE bruts>"}`. Invalide hors streaming.
    fn progress_hostcall(&mut self, call_id: HostCallId, progress_json: &str);

    /// Sérialise l'état complet du noyau (pour OPFS). Taille ≤ 12 Mio en v1.
    fn snapshot(&mut self) -> Vec<u8>;
}
