//! Tests `wasm-bindgen-test` de l'adaptateur ABI L0 (cible wasm32, §5.2).
//!
//! Lancés par `wasm-pack test --headless --chrome` (ou `--firefox`). Gate
//! `target_arch = "wasm32"` : le `cargo test` natif n'exécute pas ce fichier
//! (toute la logique est couverte par les tests natifs de `kernel`).
//!
//! Une seule instance WASM partagée : un seul test boot (`boot_flow`), les
//! autres n'en dépendent pas (cf. MUST 1, boot unique par session).

#![cfg(target_arch = "wasm32")]

use wasm_bindgen::JsValue;
use wasm_bindgen_test::wasm_bindgen_test;
use webos_wasm::{abi_version, boot, poll_outbox, snapshot, syscall, tick, version};

// Ces tests pilotent l'adaptateur ABI : on les exécute en navigateur (--chrome),
// pas en node, pour coller à la cible réelle (onglet).
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

fn boot_cfg() -> String {
    // seed 16 octets (0x00..0x0F), boot_ms 1000, TZ 0.
    r#"{"abi":1,"boot_ms":1000,"seed_b64":"AAECAwQFBgcICQoLDA0ODw==","tz_offset_min":0}"#
        .to_string()
}

#[wasm_bindgen_test]
fn abi_version_is_1() {
    assert_eq!(abi_version(), 1);
}

#[wasm_bindgen_test]
fn version_is_semver() {
    let v = version();
    assert!(!v.is_empty());
    assert!(
        v.chars().next().unwrap().is_ascii_digit(),
        "version commence par un chiffre"
    );
}

#[wasm_bindgen_test]
fn boot_flow() {
    // Boot.
    let report: serde_json::Value =
        serde_json::from_str(&boot(&boot_cfg(), JsValue::NULL)).unwrap();
    assert_eq!(report["ok"], serde_json::json!(true));
    assert_eq!(report["abi"], serde_json::json!(1));

    // init tourne → sys.ready dans l'outbox.
    tick(1016.0);
    let effects: Vec<serde_json::Value> = serde_json::from_str(&poll_outbox()).unwrap();
    assert!(
        effects
            .iter()
            .any(|e| e["topic"].as_str() == Some("sys.ready")),
        "sys.ready émis"
    );

    // syscall hôte : uptime + random.
    let up: serde_json::Value = serde_json::from_str(&syscall(0x40, "{}")).unwrap();
    assert_eq!(up["ok"], serde_json::json!(true));
    assert!(up["data"]["uptime_ms"].as_u64().is_some());

    let rnd: serde_json::Value = serde_json::from_str(&syscall(0x43, r#"{"len":8}"#)).unwrap();
    assert_eq!(rnd["ok"], serde_json::json!(true));
    assert!(rnd["data"]["data_b64"].as_str().is_some());

    // syscall inconnu → ENOSYS (8).
    let nosys: serde_json::Value = serde_json::from_str(&syscall(0x7F, "{}")).unwrap();
    assert_eq!(nosys["ok"], serde_json::json!(false));
    assert_eq!(nosys["err"]["code"], serde_json::json!(8));

    // snapshot : magic WOS1.
    let snap = snapshot();
    assert!(!snap.is_empty());
    assert_eq!(&snap[0..4], b"WOS1");
}
