# Ajouter un outil à l'agent

L'agent (`crates/agent-runtime`) planifie sur un registre **fermé** de 7 outils
défini dans `ToolRegistry::v1()` (`crates/agent-runtime/src/tools.rs`). Chaque
outil est un type Rust qui implémente le trait `Tool`, possède un **schéma JSON
fermé** (`additionalProperties: false`) et une **classe d'effet** (§5.8.1 de
[`ARCHITECTURE.md`](../ARCHITECTURE.md)).

Temps estimé : 30–45 minutes, tests compris.

---

## 1. Modèle de sécurité (à lire avant d'écrire une ligne)

| Classe d'effet | Effet | Confirmation humaine (F-16) |
|---|---|---|
| `read_only` | aucune mutation | non (auto) |
| `mutating` | écrit VFS, tue une tâche, exécute une commande | **oui** (sauf `auto_approve` session-only) |
| `network` | `http.fetch` | **oui** |
| `ui_control` | publie `ui.*` | **oui**, + quotas par minute (`rate_limit()`) |

Un outil n'appelle jamais l'hôte directement : il exécute des **syscalls** avec
l'origine de la tâche `agent.session` (`ctx.kernel.syscall_as(ctx.pid, nr, args)`,
exposé par `ctx.sys(nr, args)` dans `tools.rs`). Les capacités nécessaires sont
déclarées via `required_caps()` (§5.1) ; le runtime refuse l'appel si la tâche
ne les possède pas.

## 2. Exemple complet : `sys.env` (lecture seule)

Objectif : exposer au LLM le fuseau horaire et l'uptime du noyau sous forme d'un
petit objet JSON. Outil `read_only`, aucune confirmation.

Dans `crates/agent-runtime/src/tools.rs` :

```rust
use sys_api::{Capability, EffectClass, SC};

/// `sys.info` : informations système non sensibles (uptime + fuseau).
pub struct SysInfo;

impl Tool for SysInfo {
    fn name(&self) -> &'static str {
        "sys.info"
    }

    fn description(&self) -> &'static str {
        "Retourne l'uptime du noyau (ms) et le fuseau horaire configuré. Lecture seule."
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": [],
            "properties": {}
        })
    }

    fn effect(&self) -> EffectClass {
        EffectClass::ReadOnly
    }

    fn required_caps(&self) -> &'static [Capability] {
        &[]                    // sys_uptime (0x40) est lisible par l'hôte
    }

    fn summarize(&self, _args: &Value) -> Value {
        json!({})              // résumé whitelisté pour l'audit (aucun secret)
    }

    fn call(&self, ctx: &mut ToolCtx<'_>, _args: Value) -> ToolResult {
        match ctx.sys(SC::SYS_UPTIME, json!({})) {
            Ok(v) => {
                let payload = json!({
                    "ok": true,
                    "uptime_ms": v.get("uptime_ms").cloned().unwrap_or(json!(0)),
                });
                ToolResult::ok(&payload, json!({ "uptime_ms": payload["uptime_ms"].clone() }))
            }
            Err(e) => ToolResult::err(&e.code, e.message, json!({})),
        }
    }
}
```

Points d'attention :

- **Schéma fermé** : `"additionalProperties": false` est testé
  (`schemas_are_closed_objects`). Le runtime rejette (`BAD_TOOL_CALL`) un appel
  avec des champs inconnus ou un JSON malformé.
- **`summarize()`** ne doit contenir que des champs sûrs (chemins, tailles,
  compteurs) : il est journalisé dans `/var/log/agent/audit.jsonl` **avant**
  exécution, y compris en cas de refus. Jamais de contenu de fichier, de clé
  ou de bytes.
- **`call()`** borne ses sorties : `fs.read` tronque à `TOOL_OUTPUT_MAX`
  (64 Kio) avec le marqueur `…[tronqué]` ; faites de même pour tout retour
  volumineux (budget contexte 32 k tokens).
- **`preview()`** (optionnel) contrôle ce qu'affiche le dialogue de confirmation
  (ex. `FsWrite::preview` tronque `content` à 512 caractères). Par défaut :
  `{ "tool", "args" }`.

## 3. Enregistrer l'outil

```rust
impl ToolRegistry {
    pub fn v1() -> Self {
        Self {
            tools: vec![
                Box::new(FsRead),
                Box::new(FsWrite),
                Box::new(FsList),
                Box::new(TermExec),
                Box::new(UiNotify),
                Box::new(UiOpenApp),
                Box::new(SysUptime),
                Box::new(SysInfo),      // ← nouveau
            ],
        }
    }
}
```

Le runtime transmet automatiquement `specs()` (nom, description, schéma) au
provider LLM ; le provider `mock` reste déterministe et n'appellera le nouvel
outil que si vous ajoutez une branche dans `provider/mock.rs`.

## 4. Mettre à jour les tests et la doc

- `crates/agent-runtime/src/tools.rs` :
  `registry_has_exactly_seven_tools_with_expected_effects` → renommer et
  compléter avec le nouvel outil (`r.names()`, `eff(...)`).
- `crates/agent-runtime/tests/runtime.rs` : ajouter un test de bout en bout
  avec le provider `mock`/`ScriptedLlm` — appel nominal, schéma invalide
  (`BAD_TOOL_CALL`), capacité manquante (`EACCES`), absence de confirmation
  pour `read_only`, entrée d'audit. Voir
  `mock_prompt_summarizes_existing_file_after_terminal_creation` (fs.read) et
  `mock_prompt_creates_notes_md_after_confirmation` (fs.write + F-16) comme
  modèles.
- [`docs/OUTILS.md`](OUTILS.md) : ajouter la section de l'outil (schéma,
  exemples d'appel/résultat, classe d'effet, erreurs).
- `docs/ARCHITECTURE.md` §5.8 est normatif : un **ajout** d'outil est une
  évolution additive (v1) à signaler sur la carte de spec ; un changement de
  sémantique d'un outil existant est un breaking change (`ABI_VERSION = 2` +
  ADR).

## 5. Vérifier

```bash
cd webos
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash scripts/build.sh                 # le wasm intègre le nouvel outil
npm --prefix apps/shell run e2e       # la démo reste verte (provider mock)
```

Le binaire WASM grossit d'environ 1–3 Ko gzip par outil simple : gardez un œil
sur `scripts/budget.mjs` (plafond 1,5 Mio brut / 600 Kio gzip).

## 6. Checklist PR

- [ ] `Tool` implémenté : `name`, `description`, `schema` fermé, `effect`, `call`
- [ ] `required_caps()` correcte et testée
- [ ] `summarize()` / `preview()` sans secret ni contenu sensible
- [ ] enregistré dans `ToolRegistry::v1()` + test du registre ajusté
- [ ] tests : nominal, args invalides, capacité refusée, confirmation (si
      mutating/network/ui_control), audit
- [ ] `docs/OUTILS.md` mis à jour ; `cargo test`, clippy, fmt, budget verts
