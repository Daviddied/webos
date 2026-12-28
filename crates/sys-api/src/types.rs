//! Types partagés des contrats (§5.1, §5.2, §5.4, §5.5, §5.6, §5.7).
//! Sérialisation JSON `snake_case`, clés inconnues ignorées en lecture (§5.0.2).

use serde::{Deserialize, Serialize};

// ---- Identifiants (§5.0.4) : u32/u64 opaques, jamais réattribués. ----

/// Identifiant de tâche (processus coopératif). `0` = hôte/noyau, `1` = `init`.
pub type Pid = u32;
/// Descripteur de fichier VFS.
pub type Fd = u32;
/// Identifiant de canal IPC.
pub type ChannelId = u32;
/// Identifiant d'abonnement bus / watcher VFS.
pub type SubId = u32;
/// Identifiant de hostcall (noyau → hôte).
pub type HostCallId = u64;

// ---- Capacités (§5.1) ----

/// Capacité portée par une tâche (§5.1). Défaut refuser ; l'hôte a toutes les
/// capacités ; une tâche ne dépasse jamais les siennes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Capability {
    /// `fs.read` — lecture VFS.
    #[serde(rename = "fs.read")]
    FsRead,
    /// `fs.write` — écriture VFS.
    #[serde(rename = "fs.write")]
    FsWrite,
    /// `fs.admin` — mkdir/rm/rename.
    #[serde(rename = "fs.admin")]
    FsAdmin,
    /// `term.exec` — interpréteur CLI.
    #[serde(rename = "term.exec")]
    TermExec,
    /// `ui.control` — publication des topics `ui.*`.
    #[serde(rename = "ui.control")]
    UiControl,
    /// `net.llm` — hostcall `http.fetch`.
    #[serde(rename = "net.llm")]
    NetLlm,
    /// `agent.control` — pilotage d'agent (0x50–0x54).
    #[serde(rename = "agent.control")]
    AgentControl,
}

/// Classe d'effet d'un outil (§5.1, §5.8.1). Valeurs JSON stables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectClass {
    /// Lecture seule.
    #[serde(rename = "read_only")]
    ReadOnly,
    /// Muta l'état (VFS, tâches).
    #[serde(rename = "mutating")]
    Mutating,
    /// Appel réseau.
    #[serde(rename = "network")]
    Network,
    /// Contrôle l'UI.
    #[serde(rename = "ui_control")]
    UiControl,
}

// ---- Tâches (§5.6 groupe 0x00) ----

/// État d'une tâche coopérative (§5.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    /// Prête à être servie.
    Ready,
    /// En cours d'exécution (transitoire pendant un quantum).
    Running,
    /// Bloquée (sleep, canal, hostcall, join).
    Blocked,
    /// Terminée, en attente de récolte.
    Zombie,
}

/// Informations sur une tâche (`task_list` / `task_info`, §5.6).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskInfo {
    /// Identifiant de tâche.
    pub pid: Pid,
    /// Nom lisible (≤ 32 octets).
    pub name: String,
    /// Kind de tâche (registre figé §5.6).
    pub kind: String,
    /// État courant.
    pub state: TaskState,
    /// Tâche parente (None si lancée par l'hôte).
    pub parent: Option<Pid>,
    /// Capacités déclarées.
    pub caps: Vec<Capability>,
    /// Estimation CPU = turns × 5 000 µs (pas d'horloge interne, §5.6).
    pub cpu_us: u64,
    /// Nombre de quanta consommés.
    pub turns: u64,
    /// Uptime au moment de la création.
    pub created_uptime_ms: u64,
    /// Code de sortie si terminée.
    pub exit_code: Option<i32>,
}

// ---- VFS (§5.6 groupe 0x20, §5.7) ----

/// Nature d'un nœud VFS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    /// Fichier régulier.
    File,
    /// Dossier.
    Dir,
}

/// Métadonnées d'un nœud (`fs_stat`, §5.6).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stat {
    /// Chemin absolu normalisé.
    pub path: String,
    /// Nature du nœud.
    pub kind: NodeKind,
    /// Taille en octets (0 pour un dossier).
    pub size: u64,
    /// Horloge murale (ms epoch) à la création.
    pub created_ms: u64,
    /// Horloge murale (ms epoch) de la dernière mutation.
    pub modified_ms: u64,
    /// Génération de la dernière mutation du nœud.
    pub generation: u64,
    /// Mode POSIX simplifié (0o644 fichier, 0o755 dossier).
    pub mode: u16,
}

/// Entrée d'annuaire (`fs_list`, §5.6).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirEntry {
    /// Nom du composant final.
    pub name: String,
    /// Chemin absolu complet.
    pub path: String,
    /// Nature du nœud.
    pub kind: NodeKind,
    /// Taille en octets.
    pub size: u64,
}

// ---- IPC (§5.5) ----

/// Enveloppe de message IPC (§5.5). `payload` = objet JSON ≤ 56 Kio.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    /// Émetteur.
    pub from: Pid,
    /// Destinataire (canal ou tâche selon l'usage).
    pub to: Pid,
    /// Type de message (≤ 64 octets). `event`, `agent.user_message`, `term.input` réservés.
    pub kind: String,
    /// Charge utile (objet JSON).
    #[serde(default)]
    pub payload: serde_json::Value,
    /// Corrélation libre.
    #[serde(default)]
    pub reply_to: Option<u64>,
}

// ---- Bus d'événements (§5.4) ----

/// Effet sortant vers l'hôte (§5.2). `type` = "hostcall" ou "event".
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostEffect {
    /// Séquence monotone croissante par session.
    pub seq: u64,
    /// Nature de l'effet.
    #[serde(rename = "type")]
    pub effect_type: String,
    /// Identifiant de hostcall (si `type == "hostcall"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call_id: Option<u64>,
    /// Opération de hostcall (si `type == "hostcall"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub op: Option<String>,
    /// Arguments du hostcall (si `type == "hostcall"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args: Option<serde_json::Value>,
    /// Identifiant d'abonnement (si `type == "event"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub_id: Option<u32>,
    /// Topic (si `type == "event"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    /// Charge utile (si `type == "event"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
    /// Uptime de l'émission ms (si `type == "event"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ts_ms: Option<u64>,
}

/// Opérations de hostcall disponibles (§5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostOp {
    /// Écriture de stockage (persistance).
    #[serde(rename = "storage.write")]
    StorageWrite,
    /// Suppression de stockage.
    #[serde(rename = "storage.delete")]
    StorageDelete,
    /// Listage de stockage.
    #[serde(rename = "storage.list")]
    StorageList,
    /// Lecture de stockage.
    #[serde(rename = "storage.read")]
    StorageRead,
    /// Requête HTTP (agent LLM).
    #[serde(rename = "http.fetch")]
    HttpFetch,
    /// Journal (tous).
    #[serde(rename = "log.emit")]
    LogEmit,
}

impl HostOp {
    /// Représentation JSON de l'opération.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StorageWrite => "storage.write",
            Self::StorageDelete => "storage.delete",
            Self::StorageList => "storage.list",
            Self::StorageRead => "storage.read",
            Self::HttpFetch => "http.fetch",
            Self::LogEmit => "log.emit",
        }
    }
}

// ---- Boot (§5.2) ----

/// Limites de ressources (§5.2 BootConfig). Valeurs par défaut §5.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Nombre maximal de tâches (défaut 64).
    pub max_tasks: u32,
    /// Octets maximal du VFS (défaut 8 MiO).
    pub max_vfs_bytes: u64,
    /// Octets maximal d'un fichier (défaut 512 Kio).
    pub max_file_bytes: u64,
    /// Plafond mémoire linéaire (défaut 256 Mio).
    pub max_mem_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_tasks: 64,
            max_vfs_bytes: 8 * 1024 * 1024,
            max_file_bytes: 512 * 1024,
            max_mem_bytes: 256 * 1024 * 1024,
        }
    }
}

/// Configuration de boot (§5.2 BootConfig).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootConfig {
    /// Version d'ABI exigée (doit valoir 1).
    pub abi: u32,
    /// Horloge murale au boot (ms epoch UTC).
    pub boot_ms: u64,
    /// Graine PRNG (16 octets, base64).
    pub seed_b64: String,
    /// Décalage timezone en minutes vs UTC.
    pub tz_offset_min: i32,
    /// Limites optionnelles (bornées, warning `limits_clamped` sinon).
    #[serde(default)]
    pub limits: Option<Limits>,
    /// Boot en lecture seule (verrou mono-onglet refusé, §5.7.5).
    /// Champ **additif** (ABI v1) signalé au propriétaire §5 sur t_793e468b.
    #[serde(default)]
    pub read_only: Option<bool>,
}

/// Avertissement de boot (§5.2 BootWarning — jeu clos).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BootWarning {
    /// Aucun snapshot lisible.
    SnapshotMissing,
    /// CRC32 du snapshot invalide.
    SnapshotChecksumMismatch,
    /// ABI du snapshot incompatible.
    SnapshotAbiMismatch,
    /// Limites bornées.
    LimitsClamped,
    /// Boot en lecture seule (autre onglet).
    ReadOnlyOtherTab,
    /// Boot déjà effectué.
    AlreadyBooted,
}

/// Rapport de boot (§5.2 BootReport).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootReport {
    /// `false` seulement si boot refusé (déjà booté, ABI incompatible).
    pub ok: bool,
    /// Erreur de boot (si `ok == false`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<BootError>,
    /// ABI du noyau (1).
    pub abi: u32,
    /// Semver du build.
    pub version: String,
    /// `true` si snapshot appliqué.
    pub restored: bool,
    /// Génération VFS après restauration (0 si boot initial).
    pub generation: u64,
    /// Nombre de fichiers restaurés/créés.
    pub files: u64,
    /// Octets de fichiers.
    pub bytes: u64,
    /// Avertissements (sous-ensemble du jeu clos).
    pub warnings: Vec<BootWarning>,
}

/// Erreur de boot (§5.2).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootError {
    /// Code stable (ex. `ALREADY_BOOTED`, `ABI_MISMATCH`).
    pub code: String,
    /// Message humain.
    pub message: String,
}

// ---- Topics noyau (§5.4) — émis par le noyau, consommés par le shell ----

/// Topics émis par le noyau (§5.4). Les topics `agent.*` sont la propriété de
/// `agent-runtime` (t_0418cf73) et ne sont pas listés ici.
pub mod topic {
    /// `sys.ready` — noyau prêt.
    pub const SYS_READY: &str = "sys.ready";
    /// `sys.watchdog` — tick > 50 ms.
    pub const SYS_WATCHDOG: &str = "sys.watchdog";
    /// `sys.overflow` — outbox saturée.
    pub const SYS_OVERFLOW: &str = "sys.overflow";
    /// `task.spawned` — tâche créée.
    pub const TASK_SPAWNED: &str = "task.spawned";
    /// `task.exited` — tâche terminée.
    pub const TASK_EXITED: &str = "task.exited";
    /// `fs.changed` — mutation VFS.
    pub const FS_CHANGED: &str = "fs.changed";
    /// `fs.synced` — snapshot écrit.
    pub const FS_SYNCED: &str = "fs.synced";
    /// `fs.error` — erreur VFS/persistance.
    pub const FS_ERROR: &str = "fs.error";
    /// `term.result` — résultat term_exec (optionnel).
    pub const TERM_RESULT: &str = "term.result";
    /// `ui.notify` — notification.
    pub const UI_NOTIFY: &str = "ui.notify";
    /// `ui.open_app` — ouverture d'app.
    pub const UI_OPEN_APP: &str = "ui.open_app";
}
