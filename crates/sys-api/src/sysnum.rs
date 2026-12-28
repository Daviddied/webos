//! Numéros de syscall (§5.6). 39 entrées. Tout numéro non listé → `ENOSYS`.
//! Colonne **Origine** : `H` hôte ; `T` tâche ; `H+T` les deux.

/// Table des numéros de syscall (contrat §5.6).
#[allow(non_snake_case)]
pub mod SC {
    /// 0x00 — spawn (H+T).
    pub const SPAWN: u32 = 0x00;
    /// 0x01 — exit (T).
    pub const EXIT: u32 = 0x01;
    /// 0x02 — yield (T).
    pub const YIELD: u32 = 0x02;
    /// 0x03 — kill (H+T).
    pub const KILL: u32 = 0x03;
    /// 0x04 — task_list (H+T).
    pub const TASK_LIST: u32 = 0x04;
    /// 0x05 — task_info (H+T).
    pub const TASK_INFO: u32 = 0x05;
    /// 0x06 — sleep (T).
    pub const SLEEP: u32 = 0x06;
    /// 0x07 — join (T).
    pub const JOIN: u32 = 0x07;
    /// 0x0F — sys_abi (H+T).
    pub const SYS_ABI: u32 = 0x0F;

    /// 0x10 — channel_create (H+T).
    pub const CHANNEL_CREATE: u32 = 0x10;
    /// 0x11 — channel_send (H+T).
    pub const CHANNEL_SEND: u32 = 0x11;
    /// 0x12 — channel_recv (H+T).
    pub const CHANNEL_RECV: u32 = 0x12;
    /// 0x13 — channel_close (H+T).
    pub const CHANNEL_CLOSE: u32 = 0x13;
    /// 0x14 — bus_publish (H+T).
    pub const BUS_PUBLISH: u32 = 0x14;
    /// 0x15 — bus_subscribe (H+T).
    pub const BUS_SUBSCRIBE: u32 = 0x15;
    /// 0x16 — bus_unsubscribe (H+T).
    pub const BUS_UNSUBSCRIBE: u32 = 0x16;

    /// 0x20 — fs_open (H+T).
    pub const FS_OPEN: u32 = 0x20;
    /// 0x21 — fs_read (H+T).
    pub const FS_READ: u32 = 0x21;
    /// 0x22 — fs_write (H+T).
    pub const FS_WRITE: u32 = 0x22;
    /// 0x23 — fs_close (H+T).
    pub const FS_CLOSE: u32 = 0x23;
    /// 0x24 — fs_stat (H+T).
    pub const FS_STAT: u32 = 0x24;
    /// 0x25 — fs_list (H+T).
    pub const FS_LIST: u32 = 0x25;
    /// 0x26 — fs_mkdir (H+T).
    pub const FS_MKDIR: u32 = 0x26;
    /// 0x27 — fs_rm (H+T).
    pub const FS_RM: u32 = 0x27;
    /// 0x28 — fs_rename (H+T).
    pub const FS_RENAME: u32 = 0x28;
    /// 0x29 — fs_watch (H+T).
    pub const FS_WATCH: u32 = 0x29;
    /// 0x2A — fs_unwatch (H+T).
    pub const FS_UNWATCH: u32 = 0x2A;
    /// 0x2B — fs_sync (H+T).
    pub const FS_SYNC: u32 = 0x2B;

    /// 0x40 — sys_uptime (H+T).
    pub const SYS_UPTIME: u32 = 0x40;
    /// 0x41 — sys_stats (H+T).
    pub const SYS_STATS: u32 = 0x41;
    /// 0x42 — sys_log (H+T).
    pub const SYS_LOG: u32 = 0x42;
    /// 0x43 — sys_random (H+T).
    pub const SYS_RANDOM: u32 = 0x43;

    /// 0x50 — agent_configure (H).
    pub const AGENT_CONFIGURE: u32 = 0x50;
    /// 0x51 — agent_send (H).
    pub const AGENT_SEND: u32 = 0x51;
    /// 0x52 — agent_cancel (H).
    pub const AGENT_CANCEL: u32 = 0x52;
    /// 0x53 — agent_confirm (H).
    pub const AGENT_CONFIRM: u32 = 0x53;
    /// 0x54 — agent_state (H).
    pub const AGENT_STATE: u32 = 0x54;
    /// 0x55 — agent_audit (H+T).
    pub const AGENT_AUDIT: u32 = 0x55;

    /// 0x60 — term_exec (H+T).
    pub const TERM_EXEC: u32 = 0x60;
}

/// Nombre total de syscalls contractuels (39, §5.6).
pub const SYSCALL_COUNT: usize = 39;
