# Fixtures de conformité des contrats (§9.2)

Format d'une fixture : `steps` (`boot` / `syscall` / `tick` / `poll_outbox` /
`complete_hostcall`), `expected_outbox`, `expected_reply`. **Le noyau Rust est l'oracle** :
toute fixture doit être régénérée et validée contre `cargo test`, jamais écrite à main levée.

`mock-kernel.ts` (shell, carte `t_63780a2f`) n'est comparé qu'aux cas de forme
**CT-03, CT-05, CT-12**. **CT-11** est un test shell (Vitest + Playwright), hors fixtures ABI.

## Mapping CT → couverture exécutable

L'oracle exécutable de cette carte est `cargo test --workspace` (tests d'intégration
`crates/kernel/tests/integration.rs` + contrats `crates/sys-api/tests/contracts.rs`) et le
harnais navigateur `crates/webos-wasm/index.html`.

| ID | Résumé | Statut |
|---|---|---|
| CT-01 | boot + `sys.ready` + `sys_uptime` (uptime_ms, generation) | couvert (interruption `boot`/`sys.ready`) ; uptime/generation à figer en fixture |
| CT-02 | `fs_open create` → write → stat → list, 2× `fs.changed` | couvert (intégration VFS) |
| CT-03 | `fs_stat` absent → `ENOENT` (2) | forme mock-kernel ; erreur à figer en fixture |
| CT-04 | 3× `demo.counter`, round-robin, `turns=3` exact | couvert (intégration round-robin + harnais navigateur) |
| CT-05 | channel cap. 1, 2e send `EAGAIN` (22), FIFO | forme mock-kernel ; partiellement couvert (IPC) |
| CT-06 | `bus_subscribe ui.notify` ne reçoit que `ui.notify` | couvert par tests bus internes (topics réservés testés en Rust) |
| CT-07 | snapshot → instance neuve `boot(octets)` → `restored=true` | couvert (intégration persistance) + harnais (magic `WOS1`) |
| CT-08 | flux agent + `agent_confirm` denied/confirmed | **requiert `agent-runtime` (`t_0418cf73`)** — sans backend : `ENOTSUP` |
| CT-09 | `fs_open("/")` → `EISDIR` (15) ; `fs_rm("/")` → `EPERM` (1) | erreurs à figer en fixture |
| CT-10 | `..` franchissant la racine → `EINVAL` (6) ; `/home/user/../..` → `/` | couvert (normalisation VFS, test unitaire) |
| CT-11 | snapshot 3 fenêtres recréées par le shell | **test shell** (hors fixtures ABI) |
| CT-12 | `syscall(0x99)` → `ENOSYS` (8) ; `abi_version()===1` | forme mock-kernel ; couvert (contrats + harnais) |
| CT-13 | `fs_write` > `max_file_bytes` → `EQUOTA` (19), atomique | quota à figer en fixture |
| CT-14 | `term_exec` echo/redirection, `cat`, `ps` | couvert (intégration CLI) + harnais |

## Génération des fixtures JSON

Les fixtures `CT-03`, `CT-05`, `CT-12` (charge `mock-kernel.ts`) et celles desired par la
revue doivent être **émises par le noyau** (un harnais Rust itère les `steps` et sérialise
`expected_reply`/`expected_outbox`). Tant que cette génération n'est pas branchée, ce
répertoire ne contient que ce README : aucune fixture inventée (risque de faux oracle).

Voir aussi `../abi-v1.json` (contrat machine-readable : 39 syscalls, 22 Errno, 21 topics,
6 hostcalls, 7 capacités, 9 exports ABI L0).