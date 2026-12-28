//! Tests sys-api (§9.1) : table Errno, sérialisation JSON des fixtures,
//! numéros de syscall.

use sys_api::*;

#[test]
fn errno_table_matches_spec() {
    // Table §5.0.3 : 23 entrées (OK + 22 codes d'erreur), codes 0..=22.
    let all = Errno::all();
    assert_eq!(all.len(), 23);
    for (i, e) in all.iter().enumerate() {
        assert_eq!(e.code(), i as u32, "code {i} attendu pour {}", e.name());
    }
    // Noms stables (extraits).
    assert_eq!(Errno::Ok.name(), "OK");
    assert_eq!(Errno::Enoent.name(), "ENOENT");
    assert_eq!(Errno::Ebadf.name(), "EBADF");
    assert_eq!(Errno::Equota.name(), "EQUOTA");
    assert_eq!(Errno::Eagain.name(), "EAGAIN");
    assert_eq!(Errno::E2big.code(), 21);
    assert_eq!(Errno::Eagain.code(), 22);
}

#[test]
fn errno_serde_roundtrip() {
    let j = serde_json::to_string(&Errno::Enoent).unwrap();
    assert_eq!(j, "\"ENOENT\"");
    let e: Errno = serde_json::from_str("\"EQUOTA\"").unwrap();
    assert_eq!(e, Errno::Equota);
    assert_eq!(serde_json::to_string(&Errno::E2big).unwrap(), "\"E2BIG\"");
}

#[test]
fn capability_serde_uses_dotted_names() {
    let caps = vec![
        Capability::FsRead,
        Capability::FsWrite,
        Capability::TermExec,
        Capability::UiControl,
        Capability::NetLlm,
        Capability::AgentControl,
        Capability::FsAdmin,
    ];
    let j = serde_json::to_string(&caps).unwrap();
    assert_eq!(
        j,
        r#"["fs.read","fs.write","term.exec","ui.control","net.llm","agent.control","fs.admin"]"#
    );
    let back: Vec<Capability> = serde_json::from_str(&j).unwrap();
    assert_eq!(back, caps);
}

#[test]
fn effect_class_serde() {
    assert_eq!(
        serde_json::to_string(&EffectClass::ReadOnly).unwrap(),
        "\"read_only\""
    );
    assert_eq!(
        serde_json::to_string(&EffectClass::UiControl).unwrap(),
        "\"ui_control\""
    );
    let e: EffectClass = serde_json::from_str("\"mutating\"").unwrap();
    assert_eq!(e, EffectClass::Mutating);
}

#[test]
fn task_state_serde_snake_case() {
    assert_eq!(
        serde_json::to_string(&TaskState::Ready).unwrap(),
        "\"ready\""
    );
    assert_eq!(
        serde_json::to_string(&TaskState::Zombie).unwrap(),
        "\"zombie\""
    );
}

#[test]
fn envelope_serde_defaults() {
    // payload et reply_to optionnels (§5.5).
    let e: Envelope = serde_json::from_str(r#"{"from":1,"to":2,"kind":"x"}"#).unwrap();
    assert_eq!(e.kind, "x");
    assert!(e.payload.is_null());
    assert_eq!(e.reply_to, None);
    let out = serde_json::to_string(&e).unwrap();
    assert!(out.contains("\"kind\":\"x\""));
}

#[test]
fn syscall_numbers_are_39_and_unique() {
    // §5.6 : 39 syscalls contractuels, numéros uniques.
    let nums = [
        SC::SPAWN,
        SC::EXIT,
        SC::YIELD,
        SC::KILL,
        SC::TASK_LIST,
        SC::TASK_INFO,
        SC::SLEEP,
        SC::JOIN,
        SC::SYS_ABI,
        SC::CHANNEL_CREATE,
        SC::CHANNEL_SEND,
        SC::CHANNEL_RECV,
        SC::CHANNEL_CLOSE,
        SC::BUS_PUBLISH,
        SC::BUS_SUBSCRIBE,
        SC::BUS_UNSUBSCRIBE,
        SC::FS_OPEN,
        SC::FS_READ,
        SC::FS_WRITE,
        SC::FS_CLOSE,
        SC::FS_STAT,
        SC::FS_LIST,
        SC::FS_MKDIR,
        SC::FS_RM,
        SC::FS_RENAME,
        SC::FS_WATCH,
        SC::FS_UNWATCH,
        SC::FS_SYNC,
        SC::SYS_UPTIME,
        SC::SYS_STATS,
        SC::SYS_LOG,
        SC::SYS_RANDOM,
        SC::AGENT_CONFIGURE,
        SC::AGENT_SEND,
        SC::AGENT_CANCEL,
        SC::AGENT_CONFIRM,
        SC::AGENT_STATE,
        SC::AGENT_AUDIT,
        SC::TERM_EXEC,
    ];
    assert_eq!(nums.len(), SYSCALL_COUNT);
    let mut sorted = nums.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), SYSCALL_COUNT, "numéros de syscall dupliqués");
    // Groupes attendus.
    assert_eq!(SC::SPAWN, 0x00);
    assert_eq!(SC::TERM_EXEC, 0x60);
    assert_eq!(SC::FS_SYNC, 0x2B);
    assert_eq!(SC::SYS_ABI, 0x0F);
}

#[test]
fn limits_defaults_match_spec() {
    let l = Limits::default();
    assert_eq!(l.max_tasks, 64);
    assert_eq!(l.max_vfs_bytes, 8 * 1024 * 1024);
    assert_eq!(l.max_file_bytes, 512 * 1024);
    assert_eq!(l.max_mem_bytes, 256 * 1024 * 1024);
}

#[test]
fn boot_config_deserializes_with_optional_fields() {
    let cfg: BootConfig = serde_json::from_str(
        r#"{"abi":1,"boot_ms":1700000000000,"seed_b64":"AAAABAAAAP/3//8/","tz_offset_min":60}"#,
    )
    .unwrap();
    assert_eq!(cfg.abi, 1);
    assert!(cfg.limits.is_none());
    assert_eq!(cfg.read_only, None);
}
