/**
 * Contrat ABI L0 v1 — copie conforme §5.2 d'ARCHITECTURE.md (propriété t_793e468b).
 * Ne pas modifier sans PR §5 (procédure §5.11). Les types reflètent `abi-v1.json`
 * et `crates/sys-api/src/types.rs` du noyau (t_4bb3ee21, commit 6c31e3c).
 */

/** Version d'ABI exigée au boot (§5.2). */
export const ABI_VERSION = 1;

/** Version du shell (semver, distincte de la version noyau). */
export const SHELL_VERSION = '0.1.0';

/** Réponse syscall : succès ou erreur Errno (§5.2, §5.6). */
export type SysReply<T = unknown> =
  | { ok: true; data: T }
  | { ok: false; err: Errno };

/** Erreur Errno : code numérique stable + nom (§5.6.2). */
export interface Errno {
  code: number;
  name: ErrnoName;
  message: string;
}

/** Jeu clos des noms Errno (§5.6.2) — miroir de `abi-v1.json`. */
export type ErrnoName =
  | 'OK' | 'EPERM' | 'ENOENT' | 'EIO' | 'EBADF' | 'ENOMEM' | 'EINVAL'
  | 'ENOSPC' | 'ENOSYS' | 'EBUSY' | 'ETIMEDOUT' | 'EPIPE' | 'EACCES'
  | 'EEXIST' | 'ENOTDIR' | 'EISDIR' | 'ENAMETOOLONG' | 'EPROTO' | 'ECANCELED'
  | 'EQUOTA' | 'ENOTSUP' | 'E2BIG' | 'EAGAIN';

/** Configuration de boot (§5.2). `read_only` : champ additif ABI v1 (noyau). */
export interface BootConfig {
  abi: 1;
  /** Horloge murale au boot (ms epoch UTC). */
  boot_ms: number;
  /** Graine PRNG : 16 octets, base64, `crypto.getRandomValues`. */
  seed_b64: string;
  /** Décalage timezone vs UTC, en minutes (signe POSIX : `-getTimezoneOffset()`). */
  tz_offset_min: number;
  /** Limites optionnelles (bornées par le noyau, warning `limits_clamped`). */
  limits?: {
    max_tasks?: number;
    max_vfs_bytes?: number;
    max_file_bytes?: number;
    max_mem_bytes?: number;
  };
  /** Boot lecture seule (verrou mono-onglet refusé, §5.7.5). */
  read_only?: boolean;
}

/** Avertissement de boot — jeu clos (§5.2). */
export type BootWarning =
  | 'snapshot_missing'
  | 'snapshot_checksum_mismatch'
  | 'snapshot_abi_mismatch'
  | 'limits_clamped'
  | 'read_only_other_tab'
  | 'already_booted';

/** Rapport de boot (§5.2). */
export interface BootReport {
  ok: boolean;
  error?: { code: string; message: string };
  abi: number;
  version: string;
  restored: boolean;
  generation: number;
  files: number;
  bytes: number;
  warnings: BootWarning[];
}

/** Effet sortant noyau → hôte (§5.2, `HostEffect` de sys-api/types.rs). */
export interface HostEffect {
  seq: number;
  type: 'hostcall' | 'event';
  call_id?: number;
  op?: HostOp;
  args?: Record<string, unknown>;
  sub_id?: number;
  topic?: string;
  payload?: unknown;
  ts_ms?: number;
}

/** Opérations de hostcall (§5.3). */
export type HostOp =
  | 'storage.write' | 'storage.delete' | 'storage.list' | 'storage.read'
  | 'http.fetch' | 'log.emit';

/**
 * Module WASM généré par wasm-pack (`--target web`), 9 exports §5.2.
 * Chargé au runtime depuis `/kernel/webos_wasm.js` (public/, non bundlé).
 */
export interface WebosKernelExports {
  abi_version(): number;
  version(): string;
  /** Boot. `snapshot` : bytes du slot actif ou null. Retour BootReport JSON. */
  boot(cfgJson: string, snapshot: Uint8Array | null): string;
  /** Avance l'ordonnanceur. `nowMs` = horloge murale epoch ms. */
  tick(nowMs: number): void;
  /** Exécute un syscall. Retour SysReply JSON. */
  syscall(nr: number, argsJson: string): string;
  /** Vide et retourne l'outbox : HostEffect[] JSON. */
  poll_outbox(): string;
  /** Termine un hostcall avec son HostResult JSON. */
  complete_hostcall(callId: number, resultJson: string): void;
  /** Relaie des octets streaming (http.fetch). */
  progress_hostcall(callId: number, progressJson: string): void;
  /** Snapshot binaire magic WOS1 (≤ 12 Mio) ou null si non persistable. */
  snapshot(): Uint8Array | null;
}

/** Enveloppe d'abonnement bus (réponse 0x15). */
export interface BusSubscribeResult { sub: number }

/** Résultat term_exec (§5.6, syscall 0x60). */
export interface TermResult {
  stdout: string;
  stderr: string;
  exit_code: number;
  /** cwd effectif après exécution (changé par `cd`). */
  cwd: string;
}

/** Entrée d'annuaire VFS (§5.7, miroir Rust `DirEntry`). */
export interface DirEntry {
  name: string;
  path: string;
  kind: 'file' | 'dir';
  size: number;
}

/** Métadonnées nœud VFS (§5.7, miroir Rust `Stat`). */
export interface Stat {
  path: string;
  kind: 'file' | 'dir';
  size: number;
  created_ms: number;
  modified_ms: number;
  generation: number;
  mode: number;
}

/** Mutation VFS poussée par `fs_watch` / topic `fs.changed` (§5.7.4). */
export interface FsChanged {
  path: string;
  kind: 'created' | 'modified' | 'deleted' | 'renamed';
  generation: number;
  from?: string;
}

/** Information sur une tâche (task_list 0x04, miroir Rust `TaskInfo`). */
export interface TaskInfo {
  pid: number;
  name: string;
  kind: string;
  state: 'ready' | 'running' | 'blocked' | 'zombie';
  parent?: number;
  caps: string[];
  cpu_us: number;
  turns: number;
  created_uptime_ms: number;
  exit_code?: number;
}