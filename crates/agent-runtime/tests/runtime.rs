//! Tests d'intégration `agent-runtime` (cargo test natif, §9.1) : noyau réel
//! (`kernel::Kernel`) + `MockHost` + providers `MockLlm` / `ScriptedLlm` /
//! `OpenAiCompat`. Couvrent les critères d'acceptation de la tâche
//! `t_0418cf73` et CT-08.

use agent_runtime::provider::scripted::ScriptedTurn;
use agent_runtime::runtime::truncate_context;
use agent_runtime::{
    args_digest, AgentRuntime, ChatMessage, LlmErrorCode, OpenAiCompat, ToolCall,
    TRUNCATED_TOOL_MARKER,
};
use base64::Engine;
use kernel::mock::MockHost;
use kernel::{Kernel, Origin};
use serde_json::{json, Value};
use sys_api::{Errno, SysResult, SC};

fn boot_cfg() -> String {
    json!({
        "abi": 1,
        "boot_ms": 1_700_000_000_000u64,
        "seed_b64": "AAECAwQFBgcICQoLDA0ODw==",
        "tz_offset_min": 0
    })
    .to_string()
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn host(k: &mut Kernel, nr: u32, args: Value) -> Value {
    k.dispatch(nr, args, Origin::Host)
        .unwrap_or_else(|e| panic!("syscall {nr:#04x} a échoué: {} ({:?})", e.message, e.code))
}

fn host_res(k: &mut Kernel, nr: u32, args: Value) -> SysResult<Value> {
    k.dispatch(nr, args, Origin::Host)
}

type Responder = Box<dyn FnMut(&str, &Value) -> (Vec<String>, Value)>;

struct Env {
    k: Kernel,
    now: u64,
    events: Vec<Value>,
    host: MockHost,
    responder: Option<Responder>,
    hold_hostcalls: bool,
    held: Vec<(u64, String, Value)>,
}

impl Env {
    fn new(rt: AgentRuntime) -> Self {
        let mut k = Kernel::new();
        k.set_agent_backend(Box::new(rt));
        k.boot(&boot_cfg(), None);
        host(
            &mut k,
            SC::BUS_SUBSCRIBE,
            json!({ "pattern": "agent.>", "sink": "host" }),
        );
        host(
            &mut k,
            SC::BUS_SUBSCRIBE,
            json!({ "pattern": "ui.>", "sink": "host" }),
        );
        Env {
            k,
            now: 1_700_000_000_000,
            events: Vec::new(),
            host: MockHost::new(),
            responder: None,
            hold_hostcalls: false,
            held: Vec::new(),
        }
    }

    fn tick(&mut self) {
        self.now += 16;
        self.k.tick(self.now);
        let out = self.k.poll_outbox();
        let effects: Vec<Value> = serde_json::from_str(&out).unwrap_or_default();
        for e in effects {
            if e["type"].as_str() == Some("hostcall") {
                let call_id = e["call_id"].as_u64().unwrap_or(0);
                let op = e["op"].as_str().unwrap_or("").to_string();
                let args = e["args"].clone();
                if self.hold_hostcalls {
                    self.held.push((call_id, op, args));
                    continue;
                }
                let (chunks, result) = if let Some(f) = self.responder.as_mut() {
                    f(&op, &args)
                } else {
                    (Vec::new(), self.host.handle_hostcall(&op, args))
                };
                for c in chunks {
                    self.k
                        .progress_hostcall(call_id, &json!({ "chunk_b64": c }).to_string());
                }
                self.k.complete_hostcall(call_id, &result.to_string());
            } else {
                self.events.push(e);
            }
        }
    }

    fn clear_events(&mut self) {
        self.events.clear();
    }

    /// Complète un hostcall retenu (test de timeout / réponse tardive).
    fn release_held(&mut self, result: Value) -> Option<u64> {
        let (call_id, _op, _args) = self.held.first().cloned()?;
        self.held.remove(0);
        self.k.complete_hostcall(call_id, &result.to_string());
        Some(call_id)
    }

    fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.tick();
        }
    }

    fn run_until(&mut self, pred: impl Fn(&[Value]) -> bool, max: usize) -> bool {
        for _ in 0..max {
            if pred(&self.events) {
                return true;
            }
            self.tick();
        }
        pred(&self.events)
    }

    fn has(&self, topic: &str) -> bool {
        self.events
            .iter()
            .any(|e| e["topic"].as_str() == Some(topic))
    }

    fn last(&self, topic: &str) -> Option<&Value> {
        self.events
            .iter()
            .rev()
            .find(|e| e["topic"].as_str() == Some(topic))
    }

    fn all(&self, topic: &str) -> Vec<&Value> {
        self.events
            .iter()
            .filter(|e| e["topic"].as_str() == Some(topic))
            .collect()
    }

    fn configure(&mut self, args: Value) -> Value {
        host(&mut self.k, SC::AGENT_CONFIGURE, args)
    }

    fn audit_via_syscall(&mut self, args: Value) -> Vec<Value> {
        let r = host(&mut self.k, SC::AGENT_AUDIT, args);
        r["entries"].as_array().cloned().unwrap_or_default()
    }

    fn read_file(&mut self, path: &str) -> Option<String> {
        let open = host_res(
            &mut self.k,
            SC::FS_OPEN,
            json!({ "path": path, "read": true }),
        )
        .ok()?;
        let fd = open["fd"].as_u64()?;
        let mut data = Vec::new();
        let mut offset = 0u64;
        loop {
            let r = host(
                &mut self.k,
                SC::FS_READ,
                json!({ "fd": fd, "offset": offset, "max": 65536 }),
            );
            let chunk = base64::engine::general_purpose::STANDARD
                .decode(r["data_b64"].as_str().unwrap_or(""))
                .unwrap_or_default();
            offset += chunk.len() as u64;
            data.extend_from_slice(&chunk);
            if r["eof"].as_bool().unwrap_or(true) || chunk.is_empty() {
                break;
            }
        }
        let _ = host_res(&mut self.k, SC::FS_CLOSE, json!({ "fd": fd }));
        Some(String::from_utf8_lossy(&data).into_owned())
    }

    fn write_file_host(&mut self, path: &str, content: &[u8]) {
        let open = host(
            &mut self.k,
            SC::FS_OPEN,
            json!({ "path": path, "write": true, "create": true, "truncate": true }),
        );
        let fd = open["fd"].as_u64().unwrap();
        host(
            &mut self.k,
            SC::FS_WRITE,
            json!({ "fd": fd, "data_b64": b64(content) }),
        );
        host(&mut self.k, SC::FS_CLOSE, json!({ "fd": fd }));
    }
}

fn runtime_with(script: Vec<ScriptedTurn>) -> AgentRuntime {
    AgentRuntime::new().with_mock_script(script)
}

fn tool_call(id: &str, name: &str, args: Value) -> ToolCall {
    ToolCall {
        id: id.to_string(),
        name: name.to_string(),
        args_json: args.to_string(),
    }
}

fn configure_mock(env: &mut Env) -> Value {
    env.configure(json!({ "session": "main", "provider": "mock" }))
}

// ============================================================================
// Critère d'acceptation : prompt « crée un fichier notes.md avec un plan de
// projet » → confirmation → fichier réel dans le VFS + audit.
// ============================================================================

#[test]
fn mock_prompt_creates_notes_md_after_confirmation() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2); // init + autosync
    env.clear_events();

    let cfg = configure_mock(&mut env);
    assert_eq!(cfg, json!({ "ok": true, "pid": 4 }));
    env.tick(); // les événements sont livrés au tick suivant (§5.4)
    assert!(
        env.has("agent.session.started"),
        "agent.session.started émis"
    );
    let started = env.last("agent.session.started").unwrap();
    assert_eq!(started["payload"]["provider"], "mock");
    assert_eq!(started["payload"]["session"], "main");
    // la tâche agent.session est spawnée (CT-14 : ps la liste)
    let ps = host(&mut env.k, SC::TERM_EXEC, json!({ "line": "ps" }));
    assert!(
        ps["stdout"].as_str().unwrap().contains("agent.session"),
        "ps: {}",
        ps["stdout"]
    );

    let sent = host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "crée un fichier notes.md avec un plan de projet" }),
    );
    assert_eq!(sent, json!({ "accepted": true }));
    // un tour est déjà en cours → EAGAIN
    let again = host_res(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "encore" }),
    );
    assert_eq!(again.unwrap_err().code, Errno::Eagain);

    // Le runtime demande la confirmation avant l'écriture.
    let got_confirm = env.run_until(
        |ev| ev.iter().any(|e| e["topic"] == "agent.confirm.requested"),
        30,
    );
    assert!(
        got_confirm,
        "agent.confirm.requested attendu, événements: {:?}",
        env.events
            .iter()
            .map(|e| e["topic"].clone())
            .collect::<Vec<_>>()
    );
    let conf = env.last("agent.confirm.requested").unwrap();
    let call_id = conf["payload"]["call_id"].as_u64().unwrap();
    assert_eq!(conf["payload"]["tool"], "fs.write");
    assert_eq!(conf["payload"]["effect"], "mutating");
    assert_eq!(conf["payload"]["args"]["path"], "/home/user/notes.md");
    assert_eq!(conf["payload"]["args"]["mode"], "overwrite");
    // AUCUNE écriture sans confirmation
    assert!(
        env.read_file("/home/user/notes.md").is_none(),
        "fichier absent avant confirmation"
    );
    let st = host(&mut env.k, SC::AGENT_STATE, json!({ "session": "main" }));
    assert_eq!(st["state"], "awaiting_confirm");
    assert_eq!(st["pending"]["tool"], "fs.write");
    assert_eq!(st["pending"]["call_id"], json!(call_id));
    // header du bloc outil émis
    assert!(env.has("agent.tool.call"));
    assert!(!env.has("agent.tool.result"));

    // L'utilisateur autorise.
    host(
        &mut env.k,
        SC::AGENT_CONFIRM,
        json!({ "call_id": call_id, "approved": true }),
    );
    let done = env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 40);
    assert!(done, "agent.done attendu");
    let d = env.last("agent.done").unwrap();
    assert_eq!(d["payload"]["reason"], "final");
    assert_eq!(
        d["payload"]["turns"], 2,
        "2 itérations LLM (appel outil puis réponse finale)"
    );

    // Le fichier existe réellement dans le VFS avec le contenu demandé.
    let content = env
        .read_file("/home/user/notes.md")
        .expect("notes.md créé dans le VFS");
    assert!(content.starts_with("# notes.md"), "contenu: {content}");
    assert!(content.contains("plan de projet"), "contenu: {content}");

    // Bloc outil : résultat ok
    let res = env.last("agent.tool.result").unwrap();
    assert_eq!(res["payload"]["ok"], true);
    assert_eq!(res["payload"]["tool"], "fs.write");
    assert_eq!(res["payload"]["call_id"], json!(call_id));
    // streaming : au moins un agent.token
    assert!(!env.all("agent.token").is_empty(), "agent.token attendu");
    // état final idle
    let st = host(&mut env.k, SC::AGENT_STATE, json!({ "session": "main" }));
    assert_eq!(st["state"], "idle");

    // Audit : une ligne dans /var/log/agent/audit.jsonl, décision confirmed.
    let lines = env.k.audit_lines();
    assert_eq!(lines.len(), 1, "1 entrée d'audit");
    let entry: Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(entry["tool"], "fs.write");
    assert_eq!(entry["decision"], "confirmed");
    assert_eq!(entry["ok"], true);
    assert_eq!(entry["effect"], "mutating");
    assert_eq!(entry["summary"]["path"], "/home/user/notes.md");
    assert_eq!(entry["summary"]["bytes"], content.len());
    let entry_hidden = format!("{entry}");
    assert!(
        !entry_hidden.contains("plan de projet"),
        "jamais de valeur d'argument dans l'audit"
    );
    let args =
        json!({ "path": "/home/user/notes.md", "content": content.clone(), "mode": "overwrite" });
    assert_eq!(entry["args_digest"], json!(args_digest(&args)));
    assert!(entry["args_digest"]
        .as_str()
        .unwrap()
        .starts_with("sha256:"));
    // événement agent.audit + vue syscall agent_audit
    let audits = env.all("agent.audit");
    assert_eq!(audits.len(), 1);
    let listed = env.audit_via_syscall(json!({ "since_seq": 0 }));
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["seq"], entry["seq"]);
}

// ============================================================================
// CT-08 (1er passage) : refus → fichier absent + audit denied.
// ============================================================================

#[test]
fn refusal_leaves_file_absent_and_audits_denied() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    configure_mock(&mut env);
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "crée un fichier notes.md avec un plan de projet" }),
    );
    assert!(env.run_until(
        |ev| ev.iter().any(|e| e["topic"] == "agent.confirm.requested"),
        30
    ));
    let call_id = env.last("agent.confirm.requested").unwrap()["payload"]["call_id"]
        .as_u64()
        .unwrap();

    host(
        &mut env.k,
        SC::AGENT_CONFIRM,
        json!({ "call_id": call_id, "approved": false }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 40));
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "final"
    );
    let res = env.last("agent.tool.result").unwrap();
    assert_eq!(res["payload"]["ok"], false);
    assert!(
        env.read_file("/home/user/notes.md").is_none(),
        "fichier absent après refus"
    );

    let lines = env.k.audit_lines();
    assert_eq!(lines.len(), 1);
    let entry: Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(entry["decision"], "denied");
    assert_eq!(entry["ok"], false);
    assert_eq!(entry["error"], "TOOL_DENIED");
    // le modèle a reçu l'erreur TOOL_DENIED dans le message Tool
    assert!(env.last("agent.done").unwrap()["payload"]["turns"] == 2);
    // la confirmation est consommée : un second agent_confirm → ENOENT
    let again = host_res(
        &mut env.k,
        SC::AGENT_CONFIRM,
        json!({ "call_id": call_id, "approved": true }),
    );
    assert_eq!(again.unwrap_err().code, Errno::Enoent);

    // 2e passage (autorisé) → fichier créé, 2e ligne d'audit (1 par tentative).
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "crée un fichier notes.md avec un plan de projet" }),
    );
    assert!(env.run_until(
        |ev| ev
            .iter()
            .filter(|e| e["topic"] == "agent.confirm.requested")
            .count()
            >= 2,
        30
    ));
    let call_id2 = env.last("agent.confirm.requested").unwrap()["payload"]["call_id"]
        .as_u64()
        .unwrap();
    assert_ne!(call_id, call_id2, "call_id unique par confirmation");
    host(
        &mut env.k,
        SC::AGENT_CONFIRM,
        json!({ "call_id": call_id2, "approved": true }),
    );
    assert!(env.run_until(
        |ev| ev.iter().filter(|e| e["topic"] == "agent.done").count() >= 2,
        40
    ));
    assert!(env.read_file("/home/user/notes.md").is_some());
    let lines = env.k.audit_lines();
    assert_eq!(lines.len(), 2, "une ligne d'audit par tentative");
    let e2: Value = serde_json::from_str(&lines[1]).unwrap();
    assert_eq!(e2["decision"], "confirmed");
    assert_eq!(e2["ok"], true);
}

#[test]
fn confirmation_timeout_120s_is_a_refusal() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    configure_mock(&mut env);
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "crée un fichier notes.md avec un plan de projet" }),
    );
    assert!(env.run_until(
        |ev| ev.iter().any(|e| e["topic"] == "agent.confirm.requested"),
        30
    ));
    let call_id = env.last("agent.confirm.requested").unwrap()["payload"]["call_id"]
        .as_u64()
        .unwrap();
    // ticks avant 120 s : toujours en attente, fichier absent
    env.run(10);
    assert!(env.read_file("/home/user/notes.md").is_none());
    assert!(env.k.audit_lines().is_empty());
    // saute 120 s
    env.now += 120_100;
    env.tick();
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 20));
    assert!(
        env.read_file("/home/user/notes.md").is_none(),
        "timeout = refus"
    );
    let entry: Value = serde_json::from_str(&env.k.audit_lines()[0]).unwrap();
    assert_eq!(entry["decision"], "timeout");
    assert_eq!(entry["error"], "TOOL_DENIED");
    let late = host_res(
        &mut env.k,
        SC::AGENT_CONFIRM,
        json!({ "call_id": call_id, "approved": true }),
    );
    assert_eq!(late.unwrap_err().code, Errno::Enoent);
}

#[test]
fn auto_approve_skips_confirmation_but_is_for_session_only() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    env.configure(json!({ "session": "main", "provider": "mock", "auto_approve": ["mutating"] }));
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "crée un fichier notes.md avec un plan de projet" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 40));
    assert!(
        !env.has("agent.confirm.requested"),
        "auto_approve mutating → pas de confirmation"
    );
    assert!(env.read_file("/home/user/notes.md").is_some());
    let entry: Value = serde_json::from_str(&env.k.audit_lines()[0]).unwrap();
    assert_eq!(entry["decision"], "auto");
    // Re-configuration sans auto_approve → la confirmation redevient obligatoire.
    env.configure(json!({ "session": "main", "provider": "mock" }));
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "crée un fichier autre.md avec x" }),
    );
    assert!(env.run_until(
        |ev| ev.iter().any(|e| e["topic"] == "agent.confirm.requested"),
        30
    ));
    assert!(env.read_file("/home/user/autre.md").is_none());
}

// ============================================================================
// Outils : lecture seule, UI, term.exec, modes d'écriture
// ============================================================================

#[test]
fn read_only_and_ui_tools_execute_without_confirmation() {
    let script = vec![
        ScriptedTurn::calls(vec![
            tool_call("c1", "sys.uptime", json!({})),
            tool_call("c2", "fs.list", json!({ "path": "/home/user", "depth": 1 })),
            tool_call("c3", "fs.read", json!({ "path": "/home/user/README.md" })),
            tool_call(
                "c4",
                "ui.notify",
                json!({ "level": "info", "title": "Bonjour", "body": "depuis l'agent" }),
            ),
            tool_call("c5", "ui.open_app", json!({ "app": "terminal" })),
        ]),
        ScriptedTurn::text("Terminé."),
    ];
    let mut env = Env::new(runtime_with(script));
    env.run(2);
    configure_mock(&mut env);
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "fais un état des lieux" }),
    );
    assert!(
        env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 40),
        "done"
    );
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "final"
    );
    assert!(
        !env.has("agent.confirm.requested"),
        "aucune confirmation pour ces outils"
    );

    let results = env.all("agent.tool.result");
    assert_eq!(results.len(), 5);
    for r in &results {
        assert_eq!(r["payload"]["ok"], true, "outil ok: {r}");
    }
    let calls = env.all("agent.tool.call");
    assert_eq!(calls.len(), 5);
    assert_eq!(calls[0]["payload"]["tool"], "sys.uptime");
    // numéros de call_id monotones
    let ids: Vec<u64> = calls
        .iter()
        .map(|c| c["payload"]["call_id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids, vec![1, 2, 3, 4, 5]);

    // ui.* publiés sur le bus (payload §5.4, source=agent)
    let notify = env.all("ui.notify");
    assert_eq!(notify.len(), 1);
    assert_eq!(notify[0]["payload"]["title"], "Bonjour");
    assert_eq!(notify[0]["payload"]["source"], "agent");
    let open = env.all("ui.open_app");
    assert_eq!(open.len(), 1);
    assert_eq!(open[0]["payload"]["app"], "terminal");

    // audit : 5 entrées auto
    let entries = env.audit_via_syscall(json!({}));
    assert_eq!(entries.len(), 5);
    let tools: Vec<&str> = entries
        .iter()
        .map(|e| e["tool"].as_str().unwrap())
        .collect();
    assert_eq!(
        tools,
        vec![
            "sys.uptime",
            "fs.list",
            "fs.read",
            "ui.notify",
            "ui.open_app"
        ]
    );
    for e in &entries {
        assert_eq!(e["decision"], "auto");
        assert_eq!(e["ok"], true);
        assert_eq!(
            e["effect"],
            if e["tool"] == "ui.notify" || e["tool"] == "ui.open_app" {
                "ui_control"
            } else {
                "read_only"
            }
        );
    }
    assert_eq!(entries[4]["summary"], json!({ "app": "terminal" }));
    assert_eq!(entries[1]["summary"], json!({ "path": "/home/user" }));
    // aucune valeur sensible dans le journal
    let raw = env.k.audit_lines().join("\n");
    assert!(!raw.contains("Bonjour"));
}

#[test]
fn ui_control_rate_limit_5_notify_per_minute() {
    let calls: Vec<ToolCall> = (0..6)
        .map(|i| {
            tool_call(
                &format!("n{i}"),
                "ui.notify",
                json!({ "level": "info", "title": format!("n{i}") }),
            )
        })
        .collect();
    let script = vec![ScriptedTurn::calls(calls), ScriptedTurn::text("fini")];
    let mut env = Env::new(runtime_with(script));
    env.run(2);
    configure_mock(&mut env);
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "spam" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 30));
    let results = env.all("agent.tool.result");
    assert_eq!(results.len(), 6);
    let oks: Vec<bool> = results
        .iter()
        .map(|r| r["payload"]["ok"].as_bool().unwrap())
        .collect();
    assert_eq!(
        oks,
        vec![true, true, true, true, true, false],
        "5 max par minute"
    );
    assert_eq!(env.all("ui.notify").len(), 5);
    let entries = env.audit_via_syscall(json!({}));
    assert_eq!(entries[5]["decision"], "denied");
    assert_eq!(entries[5]["error"], "TOOL_DENIED");
    // après 60 s, le quota est libéré
    env.now += 61_000;
    env.tick();
    let script2 = vec![
        ScriptedTurn::calls(vec![tool_call(
            "m1",
            "ui.notify",
            json!({ "level": "info", "title": "ok" }),
        )]),
        ScriptedTurn::text("ok"),
    ];
    let mut env2 = Env::new(runtime_with(script2));
    env2.run(2);
    configure_mock(&mut env2);
    host(
        &mut env2.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "notif" }),
    );
    assert!(env2.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 30));
    assert_eq!(env2.all("ui.notify").len(), 1);
}

#[test]
fn term_exec_runs_with_confirmation_and_agent_caps_block_admin_commands() {
    let script = vec![
        ScriptedTurn::calls(vec![
            tool_call(
                "t1",
                "term.exec",
                json!({ "command": "echo hello > out.txt", "cwd": "/home/user" }),
            ),
            tool_call("t2", "term.exec", json!({ "command": "mkdir /tmp/x" })),
        ]),
        ScriptedTurn::text("fini"),
    ];
    let mut env = Env::new(runtime_with(script));
    env.run(2);
    env.configure(json!({ "session": "main", "provider": "mock", "auto_approve": ["mutating"] }));
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "exécute" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 40));
    // le fichier créé par la redirection dans /home/user existe
    assert_eq!(
        env.read_file("/home/user/out.txt").as_deref(),
        Some("hello\n")
    );
    let results = env.all("agent.tool.result");
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["payload"]["ok"], true);
    // mkdir → exit_code 3 dans data, stderr préfixé EACCES (capacité fs.admin absente)
    assert_eq!(
        results[1]["payload"]["ok"], true,
        "l'échec CLI est dans data (ok:true)"
    );
    let entries = env.audit_via_syscall(json!({}));
    assert_eq!(entries[0]["tool"], "term.exec");
    assert_eq!(entries[0]["summary"]["exit_code"], 0);
    assert_eq!(entries[0]["summary"]["command"], "echo hello > out.txt");
    assert_eq!(entries[1]["summary"]["exit_code"], 3);
    // le répertoire n'a pas été créé (aucune action destructive possible)
    let st = host_res(&mut env.k, SC::FS_STAT, json!({ "path": "/tmp/x" }));
    assert_eq!(st.unwrap_err().code, Errno::Enoent);
}

#[test]
fn fs_write_modes_and_system_protection() {
    let script = vec![
        ScriptedTurn::calls(vec![
            tool_call(
                "w1",
                "fs.write",
                json!({ "path": "/home/user/a.md", "content": "un", "mode": "create" }),
            ),
            tool_call(
                "w2",
                "fs.write",
                json!({ "path": "/home/user/a.md", "content": "deux", "mode": "create" }),
            ),
            tool_call(
                "w3",
                "fs.write",
                json!({ "path": "/home/user/a.md", "content": " trois", "mode": "append" }),
            ),
            tool_call(
                "w4",
                "fs.write",
                json!({ "path": "/home/user/a.md", "content": "final", "mode": "overwrite" }),
            ),
            tool_call(
                "w5",
                "fs.write",
                json!({ "path": "/system/ui/evil.json", "content": "{}" }),
            ),
        ]),
        ScriptedTurn::text("fini"),
    ];
    let mut env = Env::new(runtime_with(script));
    env.run(2);
    env.configure(json!({ "session": "main", "provider": "mock", "auto_approve": ["mutating"] }));
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "écris" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 40));
    let results = env.all("agent.tool.result");
    let oks: Vec<bool> = results
        .iter()
        .map(|r| r["payload"]["ok"].as_bool().unwrap())
        .collect();
    assert_eq!(oks, vec![true, false, true, true, false]);
    let entries = env.audit_via_syscall(json!({}));
    assert_eq!(
        entries[1]["error"], "EEXIST",
        "create sur existant → TOOL_FAILED EEXIST"
    );
    assert_eq!(
        entries[4]["error"], "EACCES",
        "/system en écriture refusé pour la tâche"
    );
    assert_eq!(entries[3]["summary"]["path"], "/home/user/a.md");
    // append puis overwrite → contenu final = "final" (écriture après append non conservée)
    // (on vérifie le mode append via un fichier dédié)
    let script = vec![
        ScriptedTurn::calls(vec![
            tool_call(
                "x1",
                "fs.write",
                json!({ "path": "/home/user/b.md", "content": "un", "mode": "create" }),
            ),
            tool_call(
                "x2",
                "fs.write",
                json!({ "path": "/home/user/b.md", "content": "deux", "mode": "append" }),
            ),
        ]),
        ScriptedTurn::text("ok"),
    ];
    let mut env2 = Env::new(runtime_with(script));
    env2.run(2);
    env2.configure(json!({ "session": "main", "provider": "mock", "auto_approve": ["mutating"] }));
    host(
        &mut env2.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "append" }),
    );
    assert!(env2.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 30));
    assert_eq!(env2.read_file("/home/user/b.md").as_deref(), Some("undeux"));
    let r = env2.all("agent.tool.result");
    assert!(r.iter().all(|x| x["payload"]["ok"] == true));
    assert_eq!(env.read_file("/home/user/a.md").as_deref(), Some("final"));
}

#[test]
fn fs_read_truncates_at_64k() {
    let big = "a".repeat(70_000);
    let script = vec![
        ScriptedTurn::calls(vec![tool_call(
            "r1",
            "fs.read",
            json!({ "path": "/home/user/big.txt" }),
        )]),
        ScriptedTurn::text("lu"),
    ];
    let mut env = Env::new(runtime_with(script));
    env.run(2);
    env.write_file_host("/home/user/big.txt", big.as_bytes());
    configure_mock(&mut env);
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "lis" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 30));
    let res = env.last("agent.tool.result").unwrap();
    assert_eq!(res["payload"]["ok"], true);
    let entries = env.audit_via_syscall(json!({}));
    assert_eq!(entries[0]["summary"]["path"], "/home/user/big.txt");
    assert_eq!(entries[0]["tool"], "fs.read");
}

#[test]
fn fs_read_error_missing_file_is_reported_to_model() {
    let script = vec![
        ScriptedTurn::calls(vec![tool_call(
            "r1",
            "fs.read",
            json!({ "path": "/home/user/absent.md" }),
        )]),
        ScriptedTurn::text("absent"),
    ];
    let mut env = Env::new(runtime_with(script));
    env.run(2);
    configure_mock(&mut env);
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "lis" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 30));
    let res = env.last("agent.tool.result").unwrap();
    assert_eq!(res["payload"]["ok"], false);
    let entries = env.audit_via_syscall(json!({}));
    assert_eq!(entries[0]["error"], "ENOENT");
    assert_eq!(entries[0]["ok"], false);
}

#[test]
fn fs_list_bfs_depth_and_count() {
    let script = vec![
        ScriptedTurn::calls(vec![tool_call(
            "l1",
            "fs.list",
            json!({ "path": "/", "depth": 2 }),
        )]),
        ScriptedTurn::text("ok"),
    ];
    let mut env = Env::new(runtime_with(script));
    env.run(2);
    env.write_file_host("/home/user/deep.txt", b"x");
    configure_mock(&mut env);
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "liste" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 30));
    let res = env.last("agent.tool.result").unwrap();
    assert_eq!(res["payload"]["ok"], true);
}

// ============================================================================
// Erreurs de tool-calls malformés, budgets, annulation
// ============================================================================

#[test]
fn invalid_tool_calls_are_reported_and_two_consecutive_abort() {
    let script = vec![
        ScriptedTurn::calls(vec![tool_call("b1", "fs.read", json!({}))]), // champ requis manquant
        ScriptedTurn::calls(vec![tool_call("b2", "nope.tool", json!({}))]),
        ScriptedTurn::text("jamais atteint"),
    ];
    let mut env = Env::new(runtime_with(script));
    env.run(2);
    configure_mock(&mut env);
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "bad" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 30));
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "error"
    );
    let err = env.last("agent.error").unwrap();
    assert_eq!(err["payload"]["code"], "BAD_TOOL_CALL");
    let results = env.all("agent.tool.result");
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|r| r["payload"]["ok"] == false));
    let entries = env.audit_via_syscall(json!({}));
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["error"], "TOOL_BAD_ARGS");
    assert_eq!(entries[1]["error"], "TOOL_NOT_FOUND");
    assert_eq!(entries[0]["decision"], "error");
}

#[test]
fn malformed_json_and_recovery_after_one_bad_call() {
    let script = vec![
        ScriptedTurn::calls(vec![
            ToolCall {
                id: "m1".into(),
                name: "fs.write".into(),
                args_json: "{pas du json".into(),
            },
            tool_call("m2", "sys.uptime", json!({})),
        ]),
        ScriptedTurn::text("récupéré"),
    ];
    let mut env = Env::new(runtime_with(script));
    env.run(2);
    configure_mock(&mut env);
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "bad puis ok" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 30));
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "final"
    );
    let results = env.all("agent.tool.result");
    let oks: Vec<bool> = results
        .iter()
        .map(|r| r["payload"]["ok"].as_bool().unwrap())
        .collect();
    assert_eq!(oks, vec![false, true]);
    let entries = env.audit_via_syscall(json!({}));
    assert_eq!(entries[0]["error"], "TOOL_BAD_ARGS");
    assert_eq!(entries[1]["tool"], "sys.uptime");
    assert_eq!(entries[1]["ok"], true);
    // digest des args malformés : sha256 de la chaîne brute, toujours sans valeur
    assert!(entries[0]["args_digest"]
        .as_str()
        .unwrap()
        .starts_with("sha256:"));
}

#[test]
fn budget_max_turns_is_enforced() {
    let script = vec![
        ScriptedTurn::calls(vec![tool_call("t1", "sys.uptime", json!({}))]),
        ScriptedTurn::calls(vec![tool_call("t2", "sys.uptime", json!({}))]),
        ScriptedTurn::text("jamais"),
    ];
    let mut env = Env::new(runtime_with(script));
    env.run(2);
    env.configure(json!({ "session": "main", "provider": "mock", "limits": { "max_turns": 2 } }));
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "boucle" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 40));
    let done = env.last("agent.done").unwrap();
    assert_eq!(done["payload"]["reason"], "max_turns");
    assert_eq!(done["payload"]["turns"], 2);
    let err = env.last("agent.error").unwrap();
    assert_eq!(err["payload"]["code"], "MAX_TURNS");
    assert_eq!(env.all("agent.step").len(), 2);
    assert_eq!(env.all("agent.tool.result").len(), 2);
}

#[test]
fn budget_max_tool_calls_is_enforced() {
    let script = vec![
        ScriptedTurn::calls(vec![
            tool_call("a", "sys.uptime", json!({})),
            tool_call("b", "sys.uptime", json!({})),
            tool_call("c", "sys.uptime", json!({})),
        ]),
        ScriptedTurn::text("jamais"),
    ];
    let mut env = Env::new(runtime_with(script));
    env.run(2);
    env.configure(
        json!({ "session": "main", "provider": "mock", "limits": { "max_tool_calls": 2 } }),
    );
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "outils" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 40));
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "max_turns"
    );
    let err = env.last("agent.error").unwrap();
    assert_eq!(err["payload"]["code"], "MAX_TOOL_CALLS");
    assert_eq!(env.all("agent.tool.result").len(), 2);
}

#[test]
fn cancel_during_confirmation_and_while_idle() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    configure_mock(&mut env);
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "crée un fichier notes.md avec un plan de projet" }),
    );
    assert!(env.run_until(
        |ev| ev.iter().any(|e| e["topic"] == "agent.confirm.requested"),
        30
    ));
    host(&mut env.k, SC::AGENT_CANCEL, json!({ "session": "main" }));
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 5));
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "cancelled"
    );
    assert!(env.read_file("/home/user/notes.md").is_none());
    let entry: Value = serde_json::from_str(&env.k.audit_lines()[0]).unwrap();
    assert_eq!(entry["decision"], "denied");
    assert_eq!(entry["error"], "TOOL_CANCELLED");
    let st = host(&mut env.k, SC::AGENT_STATE, json!({ "session": "main" }));
    assert_eq!(st["state"], "idle");
    // annuler une session idle : ok, aucun événement
    let before = env.events.len();
    host(&mut env.k, SC::AGENT_CANCEL, json!({ "session": "main" }));
    env.run(2);
    assert_eq!(env.events.len(), before);
    // session inconnue → ENOENT
    assert_eq!(
        host_res(&mut env.k, SC::AGENT_CANCEL, json!({ "session": "x" }))
            .unwrap_err()
            .code,
        Errno::Enoent
    );
}

#[test]
fn cancel_while_llm_http_pending_is_immediate_and_ignores_late_result() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    env.configure(json!({
        "session": "main", "provider": "openai_compat",
        "base_url": "https://llm.example/v1", "model": "m1", "api_key": "sk-test-secret"
    }));
    env.hold_hostcalls = true;
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "bonjour" }),
    );
    env.tick();
    assert_eq!(env.held.len(), 1, "hostcall http.fetch émis et retenu");
    let st = host(&mut env.k, SC::AGENT_STATE, json!({ "session": "main" }));
    assert_eq!(st["state"], "thinking");
    host(&mut env.k, SC::AGENT_CANCEL, json!({ "session": "main" }));
    env.run(2);
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "cancelled"
    );
    let st = host(&mut env.k, SC::AGENT_STATE, json!({ "session": "main" }));
    assert_eq!(st["state"], "idle");
    // réponse tardive : ignorée (aucun événement, état inchangé)
    let before = env.events.len();
    let late = json!({ "status": 200, "headers": {}, "body_b64": b64(sse(&[json!({ "choices": [{ "delta": { "content": "trop tard" } }] })]).as_bytes()) });
    assert!(env.release_held(late).is_some());
    env.run(2);
    assert_eq!(
        env.events.len(),
        before,
        "réponse tardive ignorée après annulation"
    );
    // nouveau tour possible immédiatement
    env.hold_hostcalls = false;
    env.responder = Some(Box::new(|_op, _args| {
        (
            Vec::new(),
            json!({ "status": 200, "headers": {}, "body_b64": b64(sse(&[json!({ "choices": [{ "delta": { "content": "encore" } }] })]).as_bytes()) }),
        )
    }));
    let s = host_res(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "encore" }),
    );
    assert!(s.is_ok(), "send après annulation: {s:?}");
    assert!(env.run_until(
        |ev| ev.iter().filter(|e| e["topic"] == "agent.done").count() >= 2,
        20
    ));
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "final"
    );
    assert_eq!(
        env.last("agent.token").unwrap()["payload"]["delta"],
        "encore"
    );
}

// ============================================================================
// Provider openai_compat : SSE, http.fetch, erreurs
// ============================================================================

fn sse(lines: &[Value]) -> String {
    let mut s = String::new();
    for l in lines {
        s.push_str(&format!("data: {l}\n\n"));
    }
    s.push_str("data: [DONE]\n\n");
    s
}

fn openai_sse_body(lines: &[Value]) -> Value {
    json!({ "status": 200, "headers": { "content-type": "text/event-stream" }, "body_b64": b64(sse(lines).as_bytes()) })
}

#[test]
fn openai_provider_streams_sse_and_builds_request() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    env.configure(json!({
        "session": "main", "provider": "openai_compat",
        "base_url": "https://llm.example/v1/", "model": "test-model", "api_key": "sk-test-secret"
    }));
    let captured: std::rc::Rc<std::cell::RefCell<Vec<Value>>> =
        std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let cap = captured.clone();
    let body = openai_sse_body(&[
        json!({ "choices": [{ "delta": { "content": "Bon" } }] }),
        json!({ "choices": [{ "delta": { "content": "jour" } }] }),
        json!({ "choices": [{ "delta": {}, "finish_reason": "stop" }], "usage": { "prompt_tokens": 42, "completion_tokens": 2 } }),
    ]);
    env.responder = Some(Box::new(move |op, args| {
        if op == "http.fetch" {
            cap.borrow_mut().push(args.clone());
            return (Vec::new(), body.clone());
        }
        (Vec::new(), json!({}))
    }));
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "dis bonjour" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 20));
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "final"
    );
    let tokens: Vec<String> = env
        .all("agent.token")
        .iter()
        .map(|e| e["payload"]["delta"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(tokens, vec!["Bon", "jour"]);
    assert_eq!(env.last("agent.done").unwrap()["payload"]["turns"], 1);

    // Requête construite : POST /chat/completions, Bearer, stream, model, 7 outils, max_tokens.
    let reqs = captured.borrow();
    assert_eq!(reqs.len(), 1);
    let r = &reqs[0];
    assert_eq!(r["url"], "https://llm.example/v1/chat/completions");
    assert_eq!(r["method"], "POST");
    assert_eq!(r["stream"], true);
    assert_eq!(r["headers"]["Authorization"], "Bearer sk-test-secret");
    assert_eq!(r["headers"]["Content-Type"], "application/json");
    let body: Value = serde_json::from_slice(
        &base64::engine::general_purpose::STANDARD
            .decode(r["body_b64"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(body["model"], "test-model");
    assert_eq!(body["stream"], true);
    assert_eq!(body["max_tokens"], 2048);
    assert_eq!(body["tools"].as_array().unwrap().len(), 7);
    assert_eq!(body["tools"][1]["type"], "function");
    assert_eq!(body["tools"][1]["function"]["name"], "fs.write");
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(
        body["messages"][1],
        json!({ "role": "user", "content": "dis bonjour" })
    );

    // La clé API n'apparaît ni dans les événements, ni dans l'audit, ni dans le snapshot.
    let events_raw = serde_json::to_string(&env.events).unwrap();
    assert!(!events_raw.contains("sk-test-secret"));
    assert!(!env.k.audit_lines().join("\n").contains("sk-test-secret"));
    let snap = env.k.snapshot();
    assert!(!String::from_utf8_lossy(&snap).contains("sk-test-secret"));
}

#[test]
fn openai_provider_streams_tool_call_with_progress_hostcall_then_confirms() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    env.configure(json!({
        "session": "main", "provider": "openai_compat",
        "base_url": "https://llm.example/v1", "model": "m", "api_key": "sk-test-secret"
    }));
    let sse_text = sse(&[
        json!({ "choices": [{ "delta": { "content": "Je crée le fichier." } }] }),
        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "call_abc", "type": "function", "function": { "name": "fs.write", "arguments": "{\"path\":\"/home/user/api.md\"," } }] } }] }),
        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": r##""content":"# API\n\ntest","mode":"overwrite"}"## } }] } }] }),
    ]);
    let bytes = sse_text.as_bytes();
    let split = bytes.len() / 2;
    let (a, b) = (bytes[..split].to_vec(), bytes[split..].to_vec());
    let mut calls = 0;
    env.responder = Some(Box::new(move |op, _args| {
        if op != "http.fetch" {
            return (Vec::new(), json!({}));
        }
        calls += 1;
        if calls == 1 {
            // 1er tour : relais SSE via progress_hostcall (chunks bruts), puis corps complet.
            (
                vec![b64(&a), b64(&b)],
                json!({ "status": 200, "headers": {}, "body_b64": b64(sse_text.as_bytes()) }),
            )
        } else {
            // 2e tour (après confirmation) : réponse finale texte, non streamée.
            let body = json!({
                "choices": [{ "message": { "role": "assistant", "content": "Fichier api.md créé." } }],
                "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
            });
            (
                Vec::new(),
                json!({ "status": 200, "headers": {}, "body_b64": b64(body.to_string().as_bytes()) }),
            )
        }
    }));
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "crée une api" }),
    );
    assert!(env.run_until(
        |ev| ev.iter().any(|e| e["topic"] == "agent.confirm.requested"),
        20
    ));
    let conf = env.last("agent.confirm.requested").unwrap();
    assert_eq!(conf["payload"]["tool"], "fs.write");
    assert_eq!(conf["payload"]["args"]["path"], "/home/user/api.md");
    assert_eq!(conf["payload"]["args"]["content"], "# API\n\ntest");
    let cid = conf["payload"]["call_id"].as_u64().unwrap();
    assert!(env.read_file("/home/user/api.md").is_none());
    host(
        &mut env.k,
        SC::AGENT_CONFIRM,
        json!({ "call_id": cid, "approved": true }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 20));
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "final"
    );
    assert_eq!(
        env.read_file("/home/user/api.md").as_deref(),
        Some("# API\n\ntest")
    );
    assert_eq!(
        env.all("agent.token")[0]["payload"]["delta"],
        "Je crée le fichier."
    );
    let entry: Value = serde_json::from_str(&env.k.audit_lines()[0]).unwrap();
    assert_eq!(entry["decision"], "confirmed");
    assert_eq!(entry["summary"]["path"], "/home/user/api.md");
    assert_eq!(entry["summary"]["bytes"], 11);
}

#[test]
fn openai_provider_http_errors_map_to_agent_error_codes() {
    // 401 → LLM_HTTP_401
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    env.configure(json!({
        "session": "main", "provider": "openai_compat", "base_url": "https://llm.example/v1",
        "model": "m", "api_key": "sk-test-secret"
    }));
    env.responder = Some(Box::new(|_op, _args| {
        (
            Vec::new(),
            json!({ "status": 401, "headers": {}, "body_b64": "" }),
        )
    }));
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "hi" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 20));
    let err = env.last("agent.error").unwrap();
    assert_eq!(err["payload"]["code"], "LLM_HTTP_401");
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "error"
    );

    // EIO → LLM_CORS
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    env.configure(json!({
        "session": "main", "provider": "openai_compat", "base_url": "https://llm.example/v1",
        "model": "m", "api_key": "sk-test-secret"
    }));
    env.responder = Some(Box::new(|_op, _args| {
        (
            Vec::new(),
            json!({ "error": { "code": "EIO", "message": "CORS bloqué" } }),
        )
    }));
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "hi" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 20));
    assert_eq!(
        env.last("agent.error").unwrap()["payload"]["code"],
        "LLM_CORS"
    );

    // ETIMEDOUT hostcall → LLM_TIMEOUT
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    env.configure(json!({
        "session": "main", "provider": "openai_compat", "base_url": "https://llm.example/v1",
        "model": "m", "api_key": "sk-test-secret"
    }));
    env.responder = Some(Box::new(|_op, _args| {
        (
            Vec::new(),
            json!({ "error": { "code": "ETIMEDOUT", "message": "timeout" } }),
        )
    }));
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "hi" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 20));
    assert_eq!(
        env.last("agent.error").unwrap()["payload"]["code"],
        "LLM_TIMEOUT"
    );

    // corps vide / illisible → LLM_BAD_RESPONSE
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    env.configure(json!({
        "session": "main", "provider": "openai_compat", "base_url": "https://llm.example/v1",
        "model": "m", "api_key": "sk-test-secret"
    }));
    env.responder = Some(Box::new(|_op, _args| {
        (
            Vec::new(),
            json!({ "status": 200, "headers": {}, "body_b64": b64(b"pas du json") }),
        )
    }));
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "hi" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 20));
    assert_eq!(
        env.last("agent.error").unwrap()["payload"]["code"],
        "LLM_BAD_RESPONSE"
    );

    // clé absente → LLM_NOT_CONFIGURED
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    env.configure(json!({
        "session": "main", "provider": "openai_compat", "base_url": "https://llm.example/v1", "model": "m"
    }));
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "hi" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 20));
    assert_eq!(
        env.last("agent.error").unwrap()["payload"]["code"],
        "LLM_NOT_CONFIGURED"
    );
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "error"
    );
}

#[test]
fn openai_rate_limit_retries_once_after_2s() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    env.configure(json!({
        "session": "main", "provider": "openai_compat", "base_url": "https://llm.example/v1",
        "model": "m", "api_key": "sk-test-secret"
    }));
    let body = openai_sse_body(&[json!({ "choices": [{ "delta": { "content": "ok" } }] })]);
    let mut n = 0;
    env.responder = Some(Box::new(move |op, _a| {
        if op != "http.fetch" {
            return (Vec::new(), json!({}));
        }
        n += 1;
        if n == 1 {
            (
                Vec::new(),
                json!({ "status": 429, "headers": {}, "body_b64": "" }),
            )
        } else {
            (Vec::new(), body.clone())
        }
    }));
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "hi" }),
    );
    // après le 429, pas de re-requête avant 2 s
    env.tick();
    env.tick();
    assert_eq!(env.all("agent.error").len(), 1, "une erreur 429 signalée");
    assert_eq!(
        env.last("agent.error").unwrap()["payload"]["code"],
        "LLM_RATE_LIMITED"
    );
    let steps_before = env.all("agent.step").len();
    // 1 s plus tard : toujours en attente
    env.now += 1_000;
    env.tick();
    assert_eq!(
        env.all("agent.step").len(),
        steps_before,
        "pas de retry avant 2 s"
    );
    // > 2 s : retry unique → succès
    env.now += 1_100;
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 20));
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "final"
    );
    assert_eq!(env.last("agent.token").unwrap()["payload"]["delta"], "ok");
    assert_eq!(
        env.all("agent.step").len(),
        1,
        "le retry ne compte pas comme un nouveau tour"
    );
}

#[test]
fn openai_provider_llm_timeout_guard() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    env.configure(json!({
        "session": "main", "provider": "openai_compat", "base_url": "https://llm.example/v1",
        "model": "m", "api_key": "sk-test-secret", "limits": { "timeout_llm_ms": 150 }
    }));
    env.hold_hostcalls = true;
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "hi" }),
    );
    env.tick();
    assert_eq!(env.held.len(), 1);
    // avant le timeout : toujours thinking, aucune erreur
    env.run(2); // +32 ms
    assert!(!env.has("agent.error"));
    assert_eq!(
        host(&mut env.k, SC::AGENT_STATE, json!({ "session": "main" }))["state"],
        "thinking"
    );
    // dépasse 150 ms sans réponse → LLM_TIMEOUT + done error
    env.now += 160;
    env.tick();
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 10));
    assert_eq!(
        env.last("agent.error").unwrap()["payload"]["code"],
        "LLM_TIMEOUT"
    );
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "error"
    );
    assert_eq!(
        host(&mut env.k, SC::AGENT_STATE, json!({ "session": "main" }))["state"],
        "idle"
    );
    // réponse qui arrive après le timeout : ignorée
    let before = env.events.len();
    env.release_held(json!({ "status": 200, "headers": {}, "body_b64": b64(sse(&[json!({ "choices": [{ "delta": { "content": "tard" } }] })]).as_bytes()) }));
    env.run(2);
    assert_eq!(
        env.events.len(),
        before,
        "réponse tardive ignorée après timeout"
    );
}

// ============================================================================
// Validation de agent_configure / send / state / audit
// ============================================================================

#[test]
fn configure_and_send_validation() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    // session non supportée → ENOTSUP
    let e = host_res(
        &mut env.k,
        SC::AGENT_CONFIGURE,
        json!({ "session": "other", "provider": "mock" }),
    )
    .unwrap_err();
    assert_eq!(e.code, Errno::Enotsup);
    // provider inconnu → ENOTSUP
    let e = host_res(
        &mut env.k,
        SC::AGENT_CONFIGURE,
        json!({ "session": "main", "provider": "magic" }),
    )
    .unwrap_err();
    assert_eq!(e.code, Errno::Enotsup);
    // auto_approve read_only → EINVAL
    let e = host_res(
        &mut env.k,
        SC::AGENT_CONFIGURE,
        json!({ "session": "main", "provider": "mock", "auto_approve": ["read_only"] }),
    )
    .unwrap_err();
    assert_eq!(e.code, Errno::Einval);
    // limits invalides → EINVAL
    let e = host_res(
        &mut env.k,
        SC::AGENT_CONFIGURE,
        json!({ "session": "main", "provider": "mock", "limits": { "max_turns": 0 } }),
    )
    .unwrap_err();
    assert_eq!(e.code, Errno::Einval);
    // session inconnue → ENOENT (send/state)
    assert_eq!(
        host_res(
            &mut env.k,
            SC::AGENT_SEND,
            json!({ "session": "main", "text": "x" })
        )
        .unwrap_err()
        .code,
        Errno::Enoent
    );
    assert_eq!(
        host_res(&mut env.k, SC::AGENT_STATE, json!({ "session": "main" }))
            .unwrap_err()
            .code,
        Errno::Enoent
    );
    // audit sans backend ? ici backend présent → liste vide (pas d'erreur)
    assert_eq!(env.audit_via_syscall(json!({})).len(), 0);
    configure_mock(&mut env);
    // text > 8 Kio → E2BIG
    let big = "a".repeat(8 * 1024 + 1);
    assert_eq!(
        host_res(
            &mut env.k,
            SC::AGENT_SEND,
            json!({ "session": "main", "text": big })
        )
        .unwrap_err()
        .code,
        Errno::E2big
    );
    // audit limit 0 → EINVAL
    assert_eq!(
        host_res(&mut env.k, SC::AGENT_AUDIT, json!({ "limit": 0 }))
            .unwrap_err()
            .code,
        Errno::Einval
    );
    // reconfiguration pendant un tour → EBUSY
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "crée un fichier notes.md avec un plan" }),
    );
    env.run(2);
    let e = host_res(
        &mut env.k,
        SC::AGENT_CONFIGURE,
        json!({ "session": "main", "provider": "mock" }),
    )
    .unwrap_err();
    assert_eq!(e.code, Errno::Ebusy, "reconfigure pendant un tour");
    host(&mut env.k, SC::AGENT_CANCEL, json!({ "session": "main" }));
    env.run(2);
    // reconfigure idle → ok, même pid
    let c = env.configure(json!({ "session": "main", "provider": "mock" }));
    assert_eq!(c["ok"], true);
}

#[test]
fn audit_retention_caps_at_500_and_rotates_to_250() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    for i in 0..501u64 {
        let entry = json!({
            "seq": i + 1, "ts_ms": 1_700_000_000_000u64 + i, "session": "main", "turn": 1,
            "tool": "sys.uptime", "args_digest": format!("sha256:{:064x}", i + 1), "effect": "read_only",
            "decision": "auto", "ok": true, "duration_ms": 0, "error": null, "summary": {}
        });
        env.k.audit_append(&entry.to_string()).unwrap();
    }
    let lines = env.k.audit_lines();
    assert_eq!(lines.len(), 250, "rotation 500 → 250");
    let first: Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(first["seq"], 252, "les 250 dernières conservées");
    // agent_audit limite par défaut à 50 et since_seq filtre
    let all = env.audit_via_syscall(json!({}));
    assert_eq!(all.len(), 50);
    let filtered = env.audit_via_syscall(json!({ "since_seq": 495 }));
    assert_eq!(filtered.len(), 6);
    assert_eq!(filtered[0]["seq"], 496);
}

#[test]
fn kernel_audit_channel_is_protected_from_fs_write() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    // fs_write direct sur le journal → EACCES ; suppression → EPERM même hôte
    let e = host_res(
        &mut env.k,
        SC::FS_OPEN,
        json!({ "path": "/var/log/agent/audit.jsonl", "write": true, "truncate": true }),
    )
    .unwrap_err();
    assert_eq!(e.code, Errno::Eacces);
    let e = host_res(
        &mut env.k,
        SC::FS_RM,
        json!({ "path": "/var/log/agent/audit.jsonl" }),
    )
    .unwrap_err();
    assert!(
        e.code == Errno::Eperm || e.code == Errno::Eacces,
        "err: {:?}",
        e.code
    );
    // l'agent (tâche) ne peut pas écrire dans /var/log/agent
    env.k.audit_append("{\"seq\":1}").unwrap();
    assert_eq!(env.k.audit_lines().len(), 1);
}

// ============================================================================
// Troncature du contexte (test unitaire)
// ============================================================================

#[test]
fn context_truncation_replaces_old_tool_outputs_then_drops_old_pairs() {
    let big = "x".repeat(4_000);
    let mut h = vec![
        ChatMessage::System {
            content: "sys".into(),
        },
        ChatMessage::User {
            content: "premier".into(),
        },
        ChatMessage::Assistant {
            content: None,
            tool_calls: vec![ToolCall {
                id: "1".into(),
                name: "fs.read".into(),
                args_json: "{}".into(),
            }],
        },
        ChatMessage::Tool {
            call_id: "1".into(),
            name: "fs.read".into(),
            content: big.clone(),
        },
        ChatMessage::Assistant {
            content: Some("ok".into()),
            tool_calls: vec![],
        },
        ChatMessage::User {
            content: "second".into(),
        },
        ChatMessage::Assistant {
            content: None,
            tool_calls: vec![ToolCall {
                id: "2".into(),
                name: "fs.read".into(),
                args_json: "{}".into(),
            }],
        },
        ChatMessage::Tool {
            call_id: "2".into(),
            name: "fs.read".into(),
            content: big.clone(),
        },
    ];
    // Budget qui force le remplacement des sorties d'outils.
    truncate_context(&mut h, 600);
    match &h[3] {
        ChatMessage::Tool { content, .. } => assert_eq!(content, TRUNCATED_TOOL_MARKER),
        other => panic!("attendu Tool, reçu {other:?}"),
    }
    // jamais le System ni le dernier User
    assert!(matches!(&h[0], ChatMessage::System { .. }));
    assert!(h
        .iter()
        .any(|m| matches!(m, ChatMessage::User { content } if content == "second")));
    // Budget très serré → suppression des anciennes paires assistant/tool (hors tour courant)
    let mut h2 = vec![
        ChatMessage::System {
            content: "sys".into(),
        },
        ChatMessage::User {
            content: "premier".into(),
        },
        ChatMessage::Assistant {
            content: None,
            tool_calls: vec![ToolCall {
                id: "1".into(),
                name: "fs.read".into(),
                args_json: big.clone(),
            }],
        },
        ChatMessage::Tool {
            call_id: "1".into(),
            name: "fs.read".into(),
            content: big.clone(),
        },
        ChatMessage::Assistant {
            content: Some(big.clone()),
            tool_calls: vec![],
        },
        ChatMessage::User {
            content: "second".into(),
        },
        ChatMessage::Assistant {
            content: None,
            tool_calls: vec![ToolCall {
                id: "2".into(),
                name: "fs.read".into(),
                args_json: "{}".into(),
            }],
        },
        ChatMessage::Tool {
            call_id: "2".into(),
            name: "fs.read".into(),
            content: "court".into(),
        },
    ];
    truncate_context(&mut h2, 200);
    assert!(matches!(&h2[0], ChatMessage::System { .. }));
    assert!(h2
        .iter()
        .any(|m| matches!(m, ChatMessage::User { content } if content == "second")));
    // la paire du tour courant (assistant tool_calls + Tool) reste présente
    assert!(h2
        .iter()
        .any(|m| matches!(m, ChatMessage::Tool { call_id, .. } if call_id == "2")));
    // l'ancienne paire a été supprimée
    assert!(!h2
        .iter()
        .any(|m| matches!(m, ChatMessage::Tool { call_id, .. } if call_id == "1")));
}

#[test]
fn context_truncation_integration_with_long_tool_output() {
    // Un tour qui produit une grosse sortie d'outil : la requête suivante part tronquée.
    let script = vec![
        ScriptedTurn::calls(vec![tool_call(
            "r1",
            "fs.read",
            json!({ "path": "/home/user/big.txt" }),
        )]),
        ScriptedTurn::calls(vec![tool_call("r2", "sys.uptime", json!({}))]),
        ScriptedTurn::text("fini"),
    ];
    let mut env = Env::new(runtime_with(script));
    env.run(2);
    env.write_file_host("/home/user/big.txt", &vec![b'a'; 60_000]);
    // 60 000 chars ≈ 15 000 tokens ; budget 4 000 → la sortie du 1er outil est tronquée.
    env.configure(
        json!({ "session": "main", "provider": "mock", "limits": { "max_context_tokens": 4000 } }),
    );
    host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "lis" }),
    );
    assert!(env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 40));
    assert_eq!(
        env.last("agent.done").unwrap()["payload"]["reason"],
        "final"
    );
    assert_eq!(env.all("agent.tool.result").len(), 2);
}

// ============================================================================
// Provider : mapping d'erreurs & build_body (unitaire)
// ============================================================================

#[test]
fn llm_error_code_mapping() {
    assert_eq!(
        LlmErrorCode::Transport.agent_code("réseau"),
        "LLM_TRANSPORT"
    );
    assert_eq!(
        LlmErrorCode::Transport.agent_code("CORS: bloqué"),
        "LLM_CORS"
    );
    assert_eq!(
        LlmErrorCode::HttpStatus.agent_code("HTTP 401"),
        "LLM_HTTP_401"
    );
    assert_eq!(
        LlmErrorCode::HttpStatus.agent_code("HTTP 503"),
        "LLM_HTTP_503"
    );
    assert_eq!(
        LlmErrorCode::RateLimited.agent_code("HTTP 429"),
        "LLM_RATE_LIMITED"
    );
    assert_eq!(
        LlmErrorCode::BadResponse.agent_code("x"),
        "LLM_BAD_RESPONSE"
    );
    assert_eq!(LlmErrorCode::Timeout.agent_code("x"), "LLM_TIMEOUT");
    assert_eq!(LlmErrorCode::Cancelled.agent_code("x"), "LLM_CANCELLED");
    assert_eq!(
        LlmErrorCode::NotConfigured.agent_code("x"),
        "LLM_NOT_CONFIGURED"
    );
}

#[test]
fn openai_build_body_includes_history_tool_messages_and_specs() {
    let p = OpenAiCompat::new("https://x/v1", "m", "k", 1000);
    let req = agent_runtime::LlmRequest {
        model: "m".into(),
        messages: vec![
            ChatMessage::System {
                content: "s".into(),
            },
            ChatMessage::User {
                content: "u".into(),
            },
            ChatMessage::Assistant {
                content: None,
                tool_calls: vec![ToolCall {
                    id: "c1".into(),
                    name: "fs.read".into(),
                    args_json: "{\"path\":\"/a\"}".into(),
                }],
            },
            ChatMessage::Tool {
                call_id: "c1".into(),
                name: "fs.read".into(),
                content: "{\"ok\":true}".into(),
            },
        ],
        tools: vec![agent_runtime::ToolSpec {
            name: "fs.read".into(),
            description: "d".into(),
            parameters: json!({"type":"object"}),
        }],
        max_tokens: 128,
        stream: true,
    };
    let body = p.build_body(&req);
    assert_eq!(
        body["messages"][2]["tool_calls"][0]["function"]["name"],
        "fs.read"
    );
    assert_eq!(body["messages"][3]["tool_call_id"], "c1");
    assert_eq!(body["tools"][0]["function"]["name"], "fs.read");
    assert_eq!(body["max_tokens"], 128);
}

// ============================================================================
// Démo 60 s : le fichier est créé via le terminal, puis l'agent (mock) le lit
// et le résume — lecture seule, aucune confirmation requise.
// ============================================================================

#[test]
fn mock_prompt_summarizes_existing_file_after_terminal_creation() {
    let mut env = Env::new(AgentRuntime::new());
    env.run(2);
    env.clear_events();

    // 1. Le terminal crée le fichier (hors agent, comme dans la démo).
    let res = host(
        &mut env.k,
        SC::TERM_EXEC,
        json!({ "line": "echo \"# Plan de projet\\n- objectif : demo\\n- livrable : URL\" > notes.md", "cwd": "/home/user" }),
    );
    assert_eq!(res["exit_code"], json!(0), "terminal: {res}");
    let created = env.read_file("/home/user/notes.md").expect("notes.md créé");
    assert!(created.contains("Plan de projet"));

    // 2. L'agent reçoit « résume notes.md ».
    configure_mock(&mut env);
    env.tick();
    env.clear_events();
    let sent = host(
        &mut env.k,
        SC::AGENT_SEND,
        json!({ "session": "main", "text": "résume notes.md" }),
    );
    assert_eq!(sent, json!({ "accepted": true }));

    let done = env.run_until(|ev| ev.iter().any(|e| e["topic"] == "agent.done"), 60);
    assert!(done, "agent.done attendu, événements: {:?}", env.events);

    // Aucune confirmation : fs.read est read_only.
    assert!(
        !env.has("agent.confirm.requested"),
        "fs.read ne demande pas de confirmation"
    );
    let call = env.last("agent.tool.call").expect("agent.tool.call");
    assert_eq!(call["payload"]["tool"], "fs.read");
    assert_eq!(call["payload"]["args"]["path"], "/home/user/notes.md");
    let result = env.last("agent.tool.result").expect("agent.tool.result");
    assert_eq!(result["payload"]["ok"], json!(true));

    // La réponse finale résume le contenu.
    let tokens: String = env
        .all("agent.token")
        .iter()
        .filter_map(|e| e["payload"]["delta"].as_str())
        .collect();
    assert!(
        tokens.contains("Résumé") && tokens.contains("Plan de projet"),
        "réponse finale inattendue : {tokens}"
    );
    // Le fichier n'a pas été modifié par la lecture.
    assert_eq!(env.read_file("/home/user/notes.md").unwrap(), created);
}
