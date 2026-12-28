//! Tests d'intégration du microkernel (cargo test natif).
//!
//! Couvrent les critères d'acceptation de la carte `t_4bb3ee21` :
//! - boot + `sys.ready` ;
//! - 3 tâches simulées en round-robin qui terminent (coopératif) ;
//! - VFS : mkdir/write/read/stat/rm via syscalls + CLI ;
//! - persistance : le FS survit à un « rechargement » (snapshot → restore) ;
//! - snapshot corrompu rejeté (CRC) ;
//! - IPC channel send/recv ;
//! - CLI 0x60.

use std::collections::HashMap;

use kernel::{base64_decode, base64_encode, Kernel, Origin};
use serde_json::{json, Value};
use sys_api::{topic, Errno, SC};

/// BootConfig minimal (seed 16 octets, boot_ms 1000, TZ 0).
fn boot_cfg() -> String {
    json!({
        "abi": 1,
        "boot_ms": 1000,
        "seed_b64": "AAECAwQFBgcICQoLDA0ODw==",
        "tz_offset_min": 0
    })
    .to_string()
}

/// Dispatch en tant qu'hôte (toutes capacités), panique sur erreur.
fn host(k: &mut Kernel, nr: u32, args: Value) -> Value {
    k.dispatch(nr, args, Origin::Host)
        .unwrap_or_else(|e| panic!("syscall {nr:#04x} a échoué: {} ({:?})", e.message, e.code))
}

/// Tire l'outbox et consigne les `task.exited` (pid → code).
fn collect_exited(k: &mut Kernel, exited: &mut HashMap<u32, i64>) {
    let outbox = k.poll_outbox();
    if let Ok(effects) = serde_json::from_str::<Vec<Value>>(&outbox) {
        for e in effects {
            if e["type"].as_str() == Some("event")
                && e["topic"].as_str() == Some(topic::TASK_EXITED)
            {
                if let (Some(pid), Some(code)) =
                    (e["payload"]["pid"].as_u64(), e["payload"]["code"].as_i64())
                {
                    exited.insert(pid as u32, code);
                }
            }
        }
    }
}

/// Le noyau démarre, renvoie un BootReport cohérent et émet `sys.ready`.
#[test]
fn boot_report_and_sys_ready() {
    let mut k = Kernel::new();
    let report = k.boot(&boot_cfg(), None);
    let r: Value = serde_json::from_str(&report).expect("BootReport JSON");
    assert_eq!(r["ok"], json!(true), "boot ok");
    assert_eq!(r["abi"], json!(1), "abi v1");
    assert!(r["version"].as_str().is_some(), "version présente");

    // init tourne au premier tick → sys.ready dans l'outbox.
    k.tick(1016);
    let outbox = k.poll_outbox();
    let effects: Vec<Value> = serde_json::from_str(&outbox).expect("outbox JSON");
    assert!(
        effects
            .iter()
            .any(|e| e["topic"].as_str() == Some(topic::SYS_READY)),
        "sys.ready émis"
    );
}

/// Boot deux fois → ALREADY_BOOTED, sans effet de bord (error = objet {code,message}).
#[test]
fn boot_idempotent() {
    let mut k = Kernel::new();
    k.boot(&boot_cfg(), None);
    let report2 = k.boot(&boot_cfg(), None);
    let r: Value = serde_json::from_str(&report2).unwrap();
    assert_eq!(r["ok"], json!(false));
    assert_eq!(r["error"]["code"], json!("ALREADY_BOOTED"));
    let warnings = r["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.as_str() == Some("already_booted")),
        "warning already_booted"
    );
}

/// 3 tâches `demo.counter` s'exécutent en round-robin et terminent (code 0).
#[test]
fn three_tasks_round_robin() {
    let mut k = Kernel::new();
    k.boot(&boot_cfg(), None);

    let mut pids = Vec::new();
    for i in 0..3 {
        let r = host(
            &mut k,
            SC::SPAWN,
            json!({ "kind": "demo.counter", "name": format!("t{i}"), "args": { "n": 3 } }),
        );
        pids.push(r["pid"].as_u64().unwrap() as u32);
    }

    // Les 3 tâches sont listées (Ready) juste après le spawn.
    let tl = host(&mut k, SC::TASK_LIST, json!({}));
    let tasks = tl["tasks"].as_array().unwrap();
    for pid in &pids {
        assert!(
            tasks
                .iter()
                .any(|t| t["pid"].as_u64().unwrap() as u32 == *pid),
            "tâche {pid} présente"
        );
    }

    // Tick jusqu'à ce que les 3 terminent (1 quantum/tick, round-robin FIFO).
    let mut exited: HashMap<u32, i64> = HashMap::new();
    for t in 0..60 {
        k.tick(1016 + t as u64 * 16);
        collect_exited(&mut k, &mut exited);
        if exited.keys().any(|p| pids.contains(p)) && pids.iter().all(|p| exited.contains_key(p)) {
            break;
        }
    }
    for pid in &pids {
        assert_eq!(exited.get(pid), Some(&0), "tâche {pid} termine avec code 0");
    }
}

/// VFS : mkdir + touch (CLI) puis open/write/read/close/stat/rm (syscalls hôte).
#[test]
fn fs_write_read_stat_rm() {
    let mut k = Kernel::new();
    k.boot(&boot_cfg(), None);

    host(&mut k, SC::TERM_EXEC, json!({ "line": "mkdir /test" }));
    host(
        &mut k,
        SC::TERM_EXEC,
        json!({ "line": "touch /test/a.txt" }),
    );

    let data = b"hello webos";
    let o = host(
        &mut k,
        SC::FS_OPEN,
        json!({ "path": "/test/a.txt", "write": true }),
    );
    let fd = o["fd"].as_u64().unwrap();
    let w = host(
        &mut k,
        SC::FS_WRITE,
        json!({ "fd": fd, "data_b64": base64_encode(data) }),
    );
    assert_eq!(w["written"].as_u64().unwrap(), data.len() as u64);
    host(&mut k, SC::FS_CLOSE, json!({ "fd": fd }));

    let st = host(&mut k, SC::FS_STAT, json!({ "path": "/test/a.txt" }));
    assert_eq!(st["size"].as_u64().unwrap(), data.len() as u64);
    assert_eq!(st["kind"].as_str().unwrap(), "file");

    let o2 = host(
        &mut k,
        SC::FS_OPEN,
        json!({ "path": "/test/a.txt", "write": false }),
    );
    let rd = host(
        &mut k,
        SC::FS_READ,
        json!({ "fd": o2["fd"].as_u64().unwrap(), "offset": 0, "max": 100 }),
    );
    let back = base64_decode(rd["data_b64"].as_str().unwrap()).unwrap();
    assert_eq!(back, data);
    host(
        &mut k,
        SC::FS_CLOSE,
        json!({ "fd": o2["fd"].as_u64().unwrap() }),
    );

    let rm = host(
        &mut k,
        SC::FS_RM,
        json!({ "path": "/test", "recursive": true }),
    );
    assert!(rm["removed"].as_u64().unwrap() >= 1);
}

/// Critère d'acceptation : le FS survit à un rechargement (snapshot → restore).
#[test]
fn fs_survives_reload_via_snapshot() {
    let mut k = Kernel::new();
    k.boot(&boot_cfg(), None);

    host(&mut k, SC::TERM_EXEC, json!({ "line": "mkdir /data" }));
    host(
        &mut k,
        SC::TERM_EXEC,
        json!({ "line": "touch /data/notes.md" }),
    );
    let o = host(
        &mut k,
        SC::FS_OPEN,
        json!({ "path": "/data/notes.md", "write": true }),
    );
    let fd = o["fd"].as_u64().unwrap();
    host(
        &mut k,
        SC::FS_WRITE,
        json!({ "fd": fd, "data_b64": base64_encode(b"persisted-content") }),
    );
    host(&mut k, SC::FS_CLOSE, json!({ "fd": fd }));

    let snap = k.snapshot();
    assert!(!snap.is_empty(), "snapshot non vide");
    assert_eq!(&snap[0..4], b"WOS1", "magic WOS1");

    // « Rechargement de page » : nouveau noyau restauré depuis le snapshot.
    let mut k2 = Kernel::new();
    let report = k2.boot(&boot_cfg(), Some(&snap));
    let r: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(r["ok"], json!(true));
    assert_eq!(r["restored"], json!(true), "snapshot restauré");

    let o2 = host(
        &mut k2,
        SC::FS_OPEN,
        json!({ "path": "/data/notes.md", "write": false }),
    );
    let rd = host(
        &mut k2,
        SC::FS_READ,
        json!({ "fd": o2["fd"].as_u64().unwrap(), "offset": 0, "max": 100 }),
    );
    let content = base64_decode(rd["data_b64"].as_str().unwrap()).unwrap();
    assert_eq!(
        content, b"persisted-content",
        "contenu survivant au rechargement"
    );
}

/// Snapshot corrompu → restauré:false + avertissement (CRC/validation).
#[test]
fn corrupt_snapshot_rejected() {
    let mut k = Kernel::new();
    k.boot(&boot_cfg(), None);
    host(&mut k, SC::TERM_EXEC, json!({ "line": "mkdir /x" }));
    let mut snap = k.snapshot();
    let len = snap.len();
    snap[len - 1] ^= 0xFF; // corrompt la fin (payload/CRC)

    let mut k2 = Kernel::new();
    let report = k2.boot(&boot_cfg(), Some(&snap));
    let r: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(
        r["ok"],
        json!(true),
        "boot continue malgré snapshot invalide"
    );
    assert_eq!(
        r["restored"],
        json!(false),
        "snapshot invalide non restauré"
    );
    let warnings = r["warnings"].as_array().unwrap();
    assert!(!warnings.is_empty(), "avertissement émis");
}

/// IPC : channel point-à-point, send/recv non bloquants (hôte).
#[test]
fn ipc_channel_send_recv() {
    let mut k = Kernel::new();
    k.boot(&boot_cfg(), None);
    let c = host(&mut k, SC::CHANNEL_CREATE, json!({ "capacity": 4 }));
    let ch = c["channel"].as_u64().unwrap();

    let s = host(
        &mut k,
        SC::CHANNEL_SEND,
        json!({ "channel": ch, "kind": "greet", "payload": { "msg": "hi" }, "to": 0 }),
    );
    assert_eq!(s["status"].as_str().unwrap(), "sent");

    let r = host(
        &mut k,
        SC::CHANNEL_RECV,
        json!({ "channel": ch, "block": false }),
    );
    assert_eq!(r["message"]["kind"].as_str().unwrap(), "greet");
    assert_eq!(r["message"]["payload"]["msg"].as_str().unwrap(), "hi");
}

/// CLI 0x60 : echo / pwd / help / commande inconnue.
#[test]
fn cli_commands() {
    let mut k = Kernel::new();
    k.boot(&boot_cfg(), None);

    let echo = host(&mut k, SC::TERM_EXEC, json!({ "line": "echo hello world" }));
    assert_eq!(echo["exit_code"].as_i64().unwrap(), 0);
    assert!(echo["stdout"].as_str().unwrap().contains("hello world"));

    let pwd = host(&mut k, SC::TERM_EXEC, json!({ "line": "pwd" }));
    assert_eq!(pwd["exit_code"].as_i64().unwrap(), 0);
    assert!(pwd["stdout"].as_str().unwrap().contains("/home/user"));

    let help = host(&mut k, SC::TERM_EXEC, json!({ "line": "help" }));
    assert_eq!(help["exit_code"].as_i64().unwrap(), 0);

    let unknown = host(&mut k, SC::TERM_EXEC, json!({ "line": "foobar" }));
    assert_eq!(
        unknown["exit_code"].as_i64().unwrap(),
        1,
        "erreur commande dans data"
    );
    assert!(unknown["stderr"]
        .as_str()
        .unwrap()
        .contains("commande inconnue"));
}

/// Syscalls système : uptime / stats / random / abi.
#[test]
fn system_syscalls() {
    let mut k = Kernel::new();
    k.boot(&boot_cfg(), None);
    k.tick(1016);

    let up = host(&mut k, SC::SYS_UPTIME, json!({}));
    assert!(up["uptime_ms"].as_u64().is_some(), "uptime_ms présent");

    let stats = host(&mut k, SC::SYS_STATS, json!({}));
    assert!(stats["tasks"].as_u64().unwrap() >= 1);

    let rnd = host(&mut k, SC::SYS_RANDOM, json!({ "len": 8 }));
    let bytes = base64_decode(rnd["data_b64"].as_str().unwrap()).unwrap();
    assert_eq!(bytes.len(), 8);

    let abi = host(&mut k, SC::SYS_ABI, json!({}));
    assert_eq!(abi["abi"], json!(1));
}

/// fs_open (§5.6) : drapeaux create/truncate/exclusive + reply `{ fd, size }`.
#[test]
fn fs_open_create_truncate_exclusive() {
    let mut k = Kernel::new();
    k.boot(&boot_cfg(), None);
    host(&mut k, SC::FS_MKDIR, json!({ "path": "/t" }));

    // create:true sur fichier absent → créé vide, reply { fd, size:0 }.
    let o = host(
        &mut k,
        SC::FS_OPEN,
        json!({ "path": "/t/new.txt", "write": true, "create": true }),
    );
    let fd = o["fd"].as_u64().unwrap();
    assert_eq!(o["size"].as_u64().unwrap(), 0, "créé vide (size 0)");
    let w = host(
        &mut k,
        SC::FS_WRITE,
        json!({ "fd": fd, "data_b64": base64_encode(b"0123456789") }),
    );
    assert_eq!(w["written"].as_u64().unwrap(), 10);
    host(&mut k, SC::FS_CLOSE, json!({ "fd": fd }));

    // réouverture (existe, sans create) → size reflète le contenu (10).
    let o2 = host(
        &mut k,
        SC::FS_OPEN,
        json!({ "path": "/t/new.txt", "write": false }),
    );
    assert_eq!(o2["size"].as_u64().unwrap(), 10, "size = octets écrits");
    host(
        &mut k,
        SC::FS_CLOSE,
        json!({ "fd": o2["fd"].as_u64().unwrap() }),
    );

    // truncate:true → remis à 0.
    let o3 = host(
        &mut k,
        SC::FS_OPEN,
        json!({ "path": "/t/new.txt", "write": true, "truncate": true }),
    );
    assert_eq!(o3["size"].as_u64().unwrap(), 0, "tronqué à 0");
    host(
        &mut k,
        SC::FS_CLOSE,
        json!({ "fd": o3["fd"].as_u64().unwrap() }),
    );

    // exclusive:true sur existant → EEXIST (13).
    let exc = k.dispatch(
        SC::FS_OPEN,
        json!({ "path": "/t/new.txt", "write": true, "exclusive": true }),
        Origin::Host,
    );
    assert_eq!(
        exc.unwrap_err().code,
        Errno::Eexist,
        "exclusive sur existant → EEXIST"
    );

    // absent sans create → ENOENT (2).
    let ne = k.dispatch(
        SC::FS_OPEN,
        json!({ "path": "/t/absent.txt", "write": false }),
        Origin::Host,
    );
    assert_eq!(
        ne.unwrap_err().code,
        Errno::Enoent,
        "absent sans create → ENOENT"
    );
}
