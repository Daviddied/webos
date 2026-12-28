/**
 * Stockage hôte — persistance du noyau (§5.7.5) et hostcalls `storage.*` (§5.3).
 *
 * Cascade de repli (probe Chromium 159 : getDirectory=true, createWritable=true) :
 *   1. OPFS avec `createWritable` sur le handle (détection exacte §5.7.5, pas
 *      seulement `getDirectory`) ;
 *   2. IndexedDB ;
 *   3. mémoire seule + bannière (signalée à l'utilisateur).
 *
 * Le fallback « Worker createSyncAccessHandle » de §5.7.5 est **inatteignable**
 * sous la CSP contractuelle (`default-src 'self'` bloque les workers `blob:` —
 * probe : BLOB_WORKER=false ; commentaire t_793e468b #202). Il est donc sauté,
 * non silencieusement : signalé au propriétaire du contrat.
 *
 * Emplacement : racine OPFS `webos/` (fichiers `snapshot`, `snapshot.bak`,
 * `meta`) — miroir du mock natif du noyau (`crates/kernel/src/mock.rs`).
 */

/** Backend de stockage interchangeable (testable en node). */
export interface StorageBackend {
  readonly kind: 'opfs' | 'idb' | 'memory';
  /** Lit un fichier logique (chemin relatif à `webos/`). null si absent. */
  read(path: string): Promise<Uint8Array | null>;
  /** Écrit (crée/écrase). */
  write(path: string, data: Uint8Array): Promise<void>;
  /** Supprime. no-op si absent. */
  delete(path: string): Promise<void>;
  /** Liste les chemins logiques (préfixe optionnel). */
  list(prefix?: string): Promise<Array<{ path: string; bytes: number }>>;
}

/** Métadonnées de snapshot (slot actif + compteur). */
export interface SnapshotMeta {
  version: 1;
  /** Slot actif : 'snapshot' ou 'snapshot.bak'. */
  active: 'snapshot' | 'snapshot.bak';
  /** Génération du dernier snapshot écrit (diagnostic). */
  generation: number;
  /** Horloge murale du dernier écrit (ms epoch). */
  written_ms: number;
}

const META_PATH = 'meta';
const SLOTS = ['snapshot', 'snapshot.bak'] as const;
export type SlotName = (typeof SLOTS)[number];

// ---------------------------------------------------------------------------
// Backend mémoire (test + dernier repli)
// ---------------------------------------------------------------------------

export class MemoryBackend implements StorageBackend {
  readonly kind = 'memory' as const;
  private files = new Map<string, Uint8Array>();

  async read(path: string): Promise<Uint8Array | null> {
    return this.files.get(path) ?? null;
  }
  async write(path: string, data: Uint8Array): Promise<void> {
    this.files.set(path, data);
  }
  async delete(path: string): Promise<void> {
    this.files.delete(path);
  }
  async list(prefix?: string): Promise<Array<{ path: string; bytes: number }>> {
    const out: Array<{ path: string; bytes: number }> = [];
    for (const [p, d] of this.files) {
      if (!prefix || p.startsWith(prefix)) out.push({ path: p, bytes: d.length });
    }
    return out;
  }
}

// ---------------------------------------------------------------------------
// Backend IndexedDB (repli 2)
// ---------------------------------------------------------------------------

const IDB_NAME = 'webos-storage';
const IDB_STORE = 'files';

function idbOpen(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(IDB_NAME, 1);
    req.onupgradeneeded = () => {
      if (!req.result.objectStoreNames.contains(IDB_STORE)) req.result.createObjectStore(IDB_STORE);
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error ?? new Error('IndexedDB open failed'));
  });
}

export class IdbBackend implements StorageBackend {
  readonly kind = 'idb' as const;
  private dbPromise: Promise<IDBDatabase> | null = null;
  private db(): Promise<IDBDatabase> {
    if (!this.dbPromise) this.dbPromise = idbOpen();
    return this.dbPromise;
  }
  async read(path: string): Promise<Uint8Array | null> {
    const db = await this.db();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(IDB_STORE, 'readonly');
      const req = tx.objectStore(IDB_STORE).get(path);
      req.onsuccess = () => resolve(req.result ? new Uint8Array(req.result as ArrayBuffer) : null);
      req.onerror = () => reject(req.error);
    });
  }
  async write(path: string, data: Uint8Array): Promise<void> {
    const db = await this.db();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(IDB_STORE, 'readwrite');
      tx.objectStore(IDB_STORE).put(data.slice().buffer, path);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
    });
  }
  async delete(path: string): Promise<void> {
    const db = await this.db();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(IDB_STORE, 'readwrite');
      tx.objectStore(IDB_STORE).delete(path);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
    });
  }
  async list(prefix?: string): Promise<Array<{ path: string; bytes: number }>> {
    const db = await this.db();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(IDB_STORE, 'readonly');
      const store = tx.objectStore(IDB_STORE);
      const req = store.openCursor();
      const out: Array<{ path: string; bytes: number }> = [];
      req.onsuccess = () => {
        const cur = req.result;
        if (cur) {
          const key = String(cur.key);
          if (!prefix || key.startsWith(prefix)) {
            const val = cur.value as ArrayBuffer;
            out.push({ path: key, bytes: val.byteLength });
          }
          cur.continue();
        } else resolve(out);
      };
      req.onerror = () => reject(req.error);
    });
  }
}

// ---------------------------------------------------------------------------
// Backend OPFS (premier choix)
// ---------------------------------------------------------------------------

export class OpfsBackend implements StorageBackend {
  readonly kind = 'opfs' as const;
  private rootPromise: Promise<FileSystemDirectoryHandle> | null = null;

  private async root(): Promise<FileSystemDirectoryHandle> {
    if (!this.rootPromise) {
      this.rootPromise = (async () => {
        const ops = await navigator.storage.getDirectory();
        return ops.getDirectoryHandle('webos', { create: true });
      })();
    }
    return this.rootPromise;
  }

  async read(path: string): Promise<Uint8Array | null> {
    try {
      const dir = await this.root();
      const fh = await dir.getFileHandle(path, { create: false });
      const file = await fh.getFile();
      return new Uint8Array(await file.arrayBuffer());
    } catch (e: unknown) {
      const err = e as { name?: string };
      if (err?.name === 'NotFoundError') return null;
      throw e;
    }
  }

  async write(path: string, data: Uint8Array): Promise<void> {
    const dir = await this.root();
    const fh = await dir.getFileHandle(path, { create: true });
    const w = await fh.createWritable();
    try {
      await w.write(data);
    } finally {
      await w.close();
    }
  }

  async delete(path: string): Promise<void> {
    try {
      const dir = await this.root();
      await dir.removeEntry(path);
    } catch (e: unknown) {
      const err = e as { name?: string };
      if (err?.name === 'NotFoundError') return;
      throw e;
    }
  }

  async list(prefix?: string): Promise<Array<{ path: string; bytes: number }>> {
    const dir = await this.root();
    const out: Array<{ path: string; bytes: number }> = [];
    // @ts-expect-error — itération async des handles (supportée Chrome/Edge/Firefox)
    for await (const [name, handle] of dir.entries()) {
      if (handle.kind !== 'file') continue;
      if (prefix && !name.startsWith(prefix)) continue;
      try {
        const file = await (handle as FileSystemFileHandle).getFile();
        out.push({ path: name, bytes: file.size });
      } catch { /* fichier disparu entre l'itération et le getFile */ }
    }
    return out;
  }
}

// ---------------------------------------------------------------------------
// Détection + fabrique
// ---------------------------------------------------------------------------

/** Détection OPFS selon §5.7.5 : getDirectory ET createWritable sur le handle. */
export function detectOpfs(): boolean {
  try {
    return !!(
      navigator.storage &&
      typeof navigator.storage.getDirectory === 'function' &&
      typeof window.FileSystemFileHandle !== 'undefined' &&
      'createWritable' in FileSystemFileHandle.prototype
    );
  } catch {
    return false;
  }
}

export interface StorageInitResult {
  backend: StorageBackend;
  /** true si le backend est mémoire seule (persistance perdue au rechargement). */
  ephemeral: boolean;
}

/**
 * Init de la cascade OPFS → IndexedDB → mémoire.
 * `onDegrade` est appelé quand un repli est utilisé (bannière utilisateur).
 */
export async function initStorage(onDegrade?: (msg: string) => void): Promise<StorageInitResult> {
  if (detectOpfs()) {
    try {
      const backend = new OpfsBackend();
      // Sonde réelle : écriture + relecture (getDirectory seul ne garantit rien).
      await backend.write('.probe', new Uint8Array([1]));
      const back = await backend.read('.probe');
      await backend.delete('.probe');
      if (!back || back.length !== 1) throw new Error('sonde OPFS invalide');
      return { backend, ephemeral: false };
    } catch (e) {
      onDegrade?.(`OPFS indisponible (${(e as Error).message}) — repli IndexedDB`);
    }
  }
  try {
    if (typeof indexedDB !== 'undefined') {
      const backend = new IdbBackend();
      await backend.write('.probe', new Uint8Array([1]));
      const back = await backend.read('.probe');
      await backend.delete('.probe');
      if (!back || back.length !== 1) throw new Error('sonde IndexedDB invalide');
      return { backend, ephemeral: false };
    }
  } catch (e) {
    onDegrade?.(`IndexedDB indisponible (${(e as Error).message}) — persistance désactivée`);
  }
  return { backend: new MemoryBackend(), ephemeral: true };
}

// ---------------------------------------------------------------------------
// Gestion des slots de snapshot (logique pure, testable)
// ---------------------------------------------------------------------------

/** Retourne le slot cible pour le prochain écrit (alternate). */
export function nextSlot(meta: SnapshotMeta | null): SlotName {
  if (!meta) return 'snapshot';
  return meta.active === 'snapshot' ? 'snapshot.bak' : 'snapshot';
}

/** Lit meta + snapshot actif ; retourne les bytes du snapshot ou null. */
export async function readActiveSnapshot(
  backend: StorageBackend
): Promise<{ meta: SnapshotMeta | null; snapshot: Uint8Array | null }> {
  let meta: SnapshotMeta | null = null;
  try {
    const raw = await backend.read(META_PATH);
    if (raw) {
      const parsed = JSON.parse(new TextDecoder().decode(raw)) as SnapshotMeta;
      if (parsed && parsed.version === 1 && (SLOTS as readonly string[]).includes(parsed.active)) {
        meta = parsed;
      }
    }
  } catch {
    meta = null; // meta corrompue → boot sans snapshot (warning kernel)
  }
  const slot = meta ? meta.active : 'snapshot';
  let snapshot: Uint8Array | null = null;
  try {
    snapshot = await backend.read(slot);
  } catch {
    snapshot = null;
  }
  if (snapshot && snapshot.length === 0) snapshot = null;
  return { meta, snapshot };
}

/**
 * Écrit un snapshot dans le slot alternatif puis bascule meta (politique
 * décrite §5.7.5 : on n'écrase jamais les deux slots).
 * Retourne le nouveau meta.
 */
export async function writeSnapshot(
  backend: StorageBackend,
  data: Uint8Array,
  generation: number
): Promise<SnapshotMeta> {
  const { meta } = await readActiveSnapshot(backend);
  const target = nextSlot(meta);
  await backend.write(target, data);
  const newMeta: SnapshotMeta = {
    version: 1,
    active: target,
    generation,
    written_ms: Date.now(),
  };
  await backend.write(META_PATH, new TextEncoder().encode(JSON.stringify(newMeta)));
  // Meilleur effort : supprimer l'ancien slot pour libérer la place.
  const other: SlotName = target === 'snapshot' ? 'snapshot.bak' : 'snapshot';
  await backend.delete(other).catch(() => {});
  return newMeta;
}