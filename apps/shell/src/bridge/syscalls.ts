/**
 * Numéros de syscall (§5.6) — miroir EXACT de `crates/sys-api/src/sysnum.rs`
 * (noyau t_4bb3ee21) et de `docs/contracts/abi-v1.json`. 39 entrées ; tout
 * numéro non listé → ENOSYS.
 */
import type { ErrnoName } from './abi';

// ---- Groupe 0x00 : tâches ----
export const SC_TASK_SPAWN = 0x00;   // {kind, name?, args?} → {pid}
export const SC_TASK_EXIT = 0x01;    // (T)
export const SC_TASK_YIELD = 0x02;   // (T)
export const SC_TASK_KILL = 0x03;    // {pid} → {}
export const SC_TASK_LIST = 0x04;    // → {tasks: TaskInfo[]}
export const SC_TASK_INFO = 0x05;    // {pid} → TaskInfo
export const SC_TASK_SLEEP = 0x06;   // (T)
export const SC_TASK_JOIN = 0x07;    // (T)
export const SC_SYS_ABI = 0x0f;      // → {abi, version}

// ---- Groupe 0x10 : IPC / bus ----
export const SC_CHANNEL_CREATE = 0x10;
export const SC_CHANNEL_SEND = 0x11;
export const SC_CHANNEL_RECV = 0x12;
export const SC_CHANNEL_CLOSE = 0x13;
export const SC_BUS_PUBLISH = 0x14;      // {topic, payload} → {} (ui.* : cap ui.control)
export const SC_BUS_SUBSCRIBE = 0x15;    // {pattern, sink, prefix?} → {sub}
export const SC_BUS_UNSUBSCRIBE = 0x16;  // {sub} → {}

// ---- Groupe 0x20 : VFS ----
export const SC_FS_OPEN = 0x20;    // {path, read?, write?, create?, truncate?, exclusive?} → {fd, size}
export const SC_FS_READ = 0x21;    // {fd, offset?, max?} → {data_b64, eof}  (max défaut 64 Kio)
export const SC_FS_WRITE = 0x22;   // {fd, data_b64} → {written}
export const SC_FS_CLOSE = 0x23;   // {fd} → {}
export const SC_FS_STAT = 0x24;    // {path} | {fd} → Stat
export const SC_FS_LIST = 0x25;    // {path} → {entries, truncated}
export const SC_FS_MKDIR = 0x26;   // {path, recursive?} → {created}
export const SC_FS_RM = 0x27;      // {path, recursive?} → {removed}
export const SC_FS_RENAME = 0x28;  // {from, to} → {}
export const SC_FS_WATCH = 0x29;   // {prefix} → {sub}
export const SC_FS_UNWATCH = 0x2a; // {sub} → {}
export const SC_FS_SYNC = 0x2b;    // → {scheduled, generation}

// ---- Groupe 0x40 : système ----
export const SC_SYS_UPTIME = 0x40;  // → {uptime_ms, ...}
export const SC_SYS_STATS = 0x41;   // → stats noyau
export const SC_SYS_LOG = 0x42;     // journal
export const SC_SYS_RANDOM = 0x43;  // {n} → {bytes_b64}

// ---- Groupe 0x50 : session agent (H) ----
export const SC_AGENT_CONFIGURE = 0x50; // AgentConfig → {pid}
export const SC_AGENT_SEND = 0x51;      // {session, text} → ack
export const SC_AGENT_CANCEL = 0x52;    // {session} → ack
export const SC_AGENT_CONFIRM = 0x53;   // {call_id, approved} → ack (dialogue shell, F-16)
export const SC_AGENT_STATE = 0x54;     // {session} → AgentState | {state:"idle"}
export const SC_AGENT_AUDIT = 0x55;     // {limit?, since_seq?} → {entries}

// ---- Groupe 0x60 : CLI ----
export const SC_TERM_EXEC = 0x60;  // {line, cwd?} → TermResult (synchrone)

/** Table Errno code → nom (§5.6.2). */
export const ERRNO_NAMES: Record<number, ErrnoName> = {
  0: 'OK', 1: 'EPERM', 2: 'ENOENT', 3: 'EIO', 4: 'EBADF', 5: 'ENOMEM',
  6: 'EINVAL', 7: 'ENOSPC', 8: 'ENOSYS', 9: 'EBUSY', 10: 'ETIMEDOUT',
  11: 'EPIPE', 12: 'EACCES', 13: 'EEXIST', 14: 'ENOTDIR', 15: 'EISDIR',
  16: 'ENAMETOOLONG', 17: 'EPROTO', 18: 'ECANCELED', 19: 'EQUOTA',
  20: 'ENOTSUP', 21: 'E2BIG', 22: 'EAGAIN',
};

/** Table Errno nom → code. */
export const ERRNO_CODES: Record<ErrnoName, number> = Object.fromEntries(
  Object.entries(ERRNO_NAMES).map(([c, n]) => [n, Number(c)])
) as Record<ErrnoName, number>;

/** Erreur JS typée portant un Errno (helpers fs du shell). */
export class SyscallError extends Error {
  readonly errno: { code: number; name: string; message: string };
  constructor(errno: { code: number; name: string; message: string }) {
    super(`${errno.name}: ${errno.message}`);
    this.name = 'SyscallError';
    this.errno = errno;
  }
}

/** Encode des octets en base64 (chunké — btoa plafonne par appel). */
export function bytesToB64(bytes: Uint8Array): string {
  let bin = '';
  const CHUNK = 0x8000;
  for (let i = 0; i < bytes.length; i += CHUNK) {
    bin += String.fromCharCode(...bytes.subarray(i, i + CHUNK));
  }
  return btoa(bin);
}

/** Décode une chaîne base64 en octets. */
export function b64ToBytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** Encode du texte UTF-8 en base64. */
export function textToB64(text: string): string {
  return bytesToB64(new TextEncoder().encode(text));
}

/** Décode du base64 en texte UTF-8. */
export function b64ToText(b64: string): string {
  return new TextDecoder().decode(b64ToBytes(b64));
}