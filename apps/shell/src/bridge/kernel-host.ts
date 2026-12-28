/**
 * Hôte du noyau (§5.2, §5.3, §5.7.5) — le « browser harness » du shell.
 *
 * Responsabilités :
 *  - charger le module WASM ABI v1 depuis `/kernel/webos_wasm.js` (public/,
 *    non bundlé — le wasm est fetché au runtime, le bundle shell reste léger) ;
 *  - boot : verrou mono-onglet `webos-writer` (ifAvailable, §5.7.5), stockage
 *    en cascade (OPFS → IndexedDB → mémoire), lecture du snapshot actif,
 *    `boot(BootConfig, snapshot)` ;
 *  - boucle `requestAnimationFrame` : `tick(nowMs)` puis `poll_outbox()`,
 *    exécution des hostcalls (`storage.*`, `http.fetch`, `log.emit`) et
 *    dispatch des événements aux abonnés locaux ;
 *  - piège (§5.2 MUST 4) : toute RuntimeError JS → recharge de l'instance,
 *    boot avec le dernier snapshot valide, notification « redémarrage » ;
 *    rate limit : >3 pièges en 10 s → interruption (pas de boucle infinie) ;
 *  - `pagehide`/`visibilitychange` : flush session + `fs_sync` (0x2B) +
 *    drain best-effort de l'outbox (géré par main.ts via flushForUnload()).
 *
 * Modèle d'événements (vérifié dans `crates/kernel/src/bus.rs`) :
 *  - les événements noyau (`sys.*`, `fs.changed`, `fs.synced`, `fs.error`,
 *    `task.*`, `term.result`) sont TOUJOURS broadcastés à l'hôte (sub_id 0) ;
 *  - les publications bus (`ui.notify`, `ui.open_app`, `agent.*`) n'atteignent
 *    que les abonnés → le shell souscrit `ui.>` et `agent.>` (sink host) ;
 *  - `fs_watch` créerait des copies en double côté hôte (broadcast + copie sub) :
 *    le filtrage préfixe de `ctx.fs.watch` est donc client-side (aucun syscall).
 */
import type {
  BootConfig, BootReport, HostEffect, SysReply, WebosKernelExports,
} from './abi';
import { ABI_VERSION } from './abi';
import {
  bytesToB64, b64ToBytes, SC_BUS_PUBLISH, SC_BUS_SUBSCRIBE, SC_FS_SYNC,
  SC_TASK_LIST, SC_TERM_EXEC,
} from './syscalls';
import {
  initStorage, readActiveSnapshot, writeSnapshot,
  type StorageBackend, type SnapshotMeta,
} from './storage';

/** Callback d'événement (topic résolu, payload, uptime ms). */
export type EventListener = (topic: string, payload: unknown, tsMs: number) => void;

/** Glue wasm-pack + initialiseur. */
type KernelModule = WebosKernelExports & { default: (m?: Uint8Array) => Promise<void> };

/** Options d'init de l'hôte. */
export interface KernelHostOptions {
  /** URL du glue JS du noyau (défaut : BASE_URL + kernel/webos_wasm.js). */
  moduleUrl?: string;
  /** Mise à jour du texte de l'écran de boot. */
  onStatus?: (msg: string) => void;
  /** Dégradation / incident (bannière utilisateur). */
  onDegrade?: (msg: string) => void;
  /** Avertissement de boot (§5.2 BootWarning). */
  onWarning?: (w: string) => void;
  /** Noyau prêt (sys.ready reçu). */
  onReady?: (report: BootReport) => void;
  /** Hook perf : delta de frame (ms), appelé avant tick. */
  onFrame?: (deltaMs: number) => void;
}

/** Stats perf internes (ring buffer 600 frames). */
export class FrameStats {
  private buf = new Float64Array(600);
  private idx = 0;
  private count = 0;
  record(deltaMs: number): void {
    this.buf[this.idx] = deltaMs;
    this.idx = (this.idx + 1) % this.buf.length;
    if (this.count < this.buf.length) this.count++;
  }
  /** P95 des deltas enregistrés (ms). 0 si vide. */
  p95(): number {
    if (this.count === 0) return 0;
    const sorted = Array.from(this.buf.subarray(0, this.count)).sort((a, b) => a - b);
    const i = Math.min(sorted.length - 1, Math.floor(sorted.length * 0.95));
    return sorted[i];
  }
  /** FPS estimé sur les 60 dernières frames. */
  fps(): number {
    const n = Math.min(this.count, 60);
    if (n === 0) return 0;
    let sum = 0;
    for (let i = 0; i < n; i++) {
      sum += this.buf[(this.idx - 1 - i + this.buf.length * 2) % this.buf.length];
    }
    const avg = sum / n;
    return avg > 0 ? 1000 / avg : 0;
  }
  reset(): void { this.idx = 0; this.count = 0; }
}

interface TrapRecord { t: number }

export class KernelHost {
  readonly perf = new FrameStats();
  /** Coût JS par frame (tick + outbox + hostcalls + dispatch) — budget frame. */
  readonly perfWork = new FrameStats();
  /** true si boot lecture seule (verrou refusé, §5.7.5). */
  readOnly = false;
  /** true si persistance mémoire seule (bannière requise). */
  ephemeral = false;
  ready = false;

  private mod: KernelModule | null = null;
  private backend: StorageBackend | null = null;
  private meta: SnapshotMeta | null = null;
  private lastSnapshot: Uint8Array | null = null;
  private listeners = new Map<string, Set<EventListener>>();
  private subIds: number[] = [];
  private rafId = 0;
  private running = false;
  private lastFrameTs = 0;
  private httpInflight = 0;
  private traps: TrapRecord[] = [];
  private bootCfg: BootConfig | null = null;
  private bootReport: BootReport | null = null;
  private opts: KernelHostOptions = {};
  private disposed = false;

  // -------------------------------------------------------------------------
  // Init / boot
  // -------------------------------------------------------------------------

  async init(opts: KernelHostOptions = {}): Promise<BootReport> {
    this.opts = opts;
    opts.onStatus?.('Chargement du noyau…');

    // 1. Glue JS + instanciation WASM. La CSP de prod exige
    //    `script-src 'self' 'wasm-unsafe-eval'` (probe Chromium 159,
    //    commentaire t_793e468b #202) : sans ce mot-clé, CSP3 bloque la
    //    compilation WebAssembly et le noyau ne démarre pas.
    const url = opts.moduleUrl ?? this.defaultModuleUrl();
    const mod = (await import(/* @vite-ignore */ url)) as KernelModule;
    // Instanciation WASM d'abord : les exports du glue référencent le singleton
    // `wasm` (abi_version AVANT default() → TypeError, vérifié headless).
    await mod.default(); // fetch du .wasm adjacent + instantiate (same-origin)
    const abi = mod.abi_version();
    if (abi !== ABI_VERSION) {
      throw new Error(`ABI incompatible : noyau ${abi}, shell exige ${ABI_VERSION}`);
    }
    this.mod = mod;
    opts.onStatus?.(`Noyau v${mod.version()} — initialisation…`);

    // 2. Verrou mono-onglet (§5.7.5) : navigator.locks « webos-writer ».
    this.readOnly = !(await this.acquireWriterLock());

    // 3. Stockage en cascade OPFS → IndexedDB → mémoire.
    opts.onStatus?.('Stockage…');
    const st = await initStorage(opts.onDegrade);
    this.backend = st.backend;
    this.ephemeral = st.ephemeral;

    // 4. Snapshot actif + boot.
    opts.onStatus?.('Boot du noyau…');
    const { snapshot } = await readActiveSnapshot(this.backend);
    const seed = new Uint8Array(16);
    crypto.getRandomValues(seed);
    this.bootCfg = {
      abi: 1,
      boot_ms: Date.now(),
      seed_b64: bytesToB64(seed),
      tz_offset_min: -new Date().getTimezoneOffset(),
      read_only: this.readOnly ? true : undefined,
    };
    const rep = JSON.parse(this.mod.boot(JSON.stringify(this.bootCfg), snapshot)) as BootReport;
    this.bootReport = rep;
    if (!rep.ok) {
      throw new Error(`boot refusé : ${rep.error?.code ?? '?'} — ${rep.error?.message ?? ''}`);
    }
    // Premier démarrage (aucun snapshot) : l'absence de snapshot est normale,
    // ne pas afficher de bannière d'avertissement anxiogène.
    const hadSnapshot = snapshot != null && snapshot.length > 0;
    for (const w of rep.warnings) {
      if (!hadSnapshot && String(w).toLowerCase().includes('snapshot_missing')) continue;
      opts.onWarning?.(w);
    }

    // 5. Abonnements bus (ui.>, agent.> — les seuls non broadcastés).
    this.subscribeHostTopics();
    return rep;
  }

  private defaultModuleUrl(): string {
    const base = import.meta.env.BASE_URL || '/';
    const b = base.endsWith('/') ? base : base + '/';
    return new URL(b, document.baseURI).href + 'kernel/webos_wasm.js';
  }

  /**
   * Demande le verrou « webos-writer » et le tient pour la session.
   * `ifAvailable:true` → refus immédiat si un autre onglet le tient
   * (boot lecture seule). Grace 250 ms : au-delà, on considère le verrou
   * non acquis (documenté ; le backend de locks est en pratique instantané).
   */
  private async acquireWriterLock(): Promise<boolean> {
    try {
      if (!('locks' in navigator)) return true; // pas de Web Locks → acquis
      let held = false;
      const req = navigator.locks.request('webos-writer', { ifAvailable: true }, () => {
        held = true;
        return new Promise<void>(() => {}); // tient le verrou jusqu'à la fermeture
      });
      await Promise.race([req, new Promise((r) => setTimeout(r, 250))]);
      return held;
    } catch {
      return true; // API indisponible → on tente le boot normal
    }
  }

  /** Rapport de boot (après init). */
  get report(): BootReport | null { return this.bootReport; }
  /** Version noyau (ABI `version()`). */
  kernelVersion(): string {
    try { return this.mod?.version() ?? '?'; } catch { return '?'; }
  }

  // -------------------------------------------------------------------------
  // Syscalls (sync) — utilisés par les helpers AppContext
  // -------------------------------------------------------------------------

  syscall(nr: number, args: Record<string, unknown> = {}): SysReply {
    if (!this.mod) return { ok: false, err: { code: 8, name: 'ENOSYS', message: 'noyau non chargé' } };
    try {
      return JSON.parse(this.mod.syscall(nr, JSON.stringify(args))) as SysReply;
    } catch (e) {
      return { ok: false, err: { code: 3, name: 'EIO', message: String(e) } };
    }
  }

  /** Publish bus (0x14). Caps hôte : toutes (§5.1). */
  publish(topic: string, payload: Record<string, unknown>): void {
    this.syscall(SC_BUS_PUBLISH, { topic, payload });
  }

  taskList(): unknown[] {
    const r = this.syscall(SC_TASK_LIST);
    return r.ok && Array.isArray((r.data as { tasks?: unknown[] }).tasks)
      ? (r.data as { tasks: unknown[] }).tasks : [];
  }

  termExec(line: string, cwd: string): SysReply {
    return this.syscall(SC_TERM_EXEC, { line, cwd });
  }

  /** fs_sync (0x2B) — schedule un snapshot write-behind (≤500 ms). */
  fsSync(): void {
    this.syscall(SC_FS_SYNC);
  }

  /**
   * Flush avant déchargement (pagehide/visibilitychange) : best-effort.
   * Les syscalls sont synchrones ; le snapshot write-behind est déclenché,
   * son hostcall storage.write est exécuté si le drain tient dans le budget
   * navigateur (sinon l'autosync de 500 ms a déjà couvert les mutations).
   */
  flushForUnload(): void {
    try {
      this.fsSync();
      const outbox = this.mod?.poll_outbox();
      if (outbox) {
        const effects = JSON.parse(outbox) as HostEffect[];
        for (const eff of effects) {
          if (eff.type === 'hostcall' && eff.call_id != null && eff.op === 'storage.write' && this.backend) {
            // Écriture directe (sync OPFS/IDB non garantie au unload ; best effort).
            const path = typeof eff.args?.path === 'string' ? eff.args.path : 'snapshot';
            const data = b64ToBytes(String(eff.args?.data_b64 ?? ''));
            void this.backend.write(path, data).catch(() => {});
            try { this.mod?.complete_hostcall(eff.call_id, JSON.stringify({ bytes: data.length })); } catch { /* instance morte */ }
          }
        }
      }
    } catch (e) {
      console.warn('[host] flush unload best-effort échoué', e);
    }
  }

  dispose(): void {
    this.disposed = true;
    this.stopLoop();
  }

  // -------------------------------------------------------------------------
  // Abonnements locaux (chrome + apps)
  // -------------------------------------------------------------------------

  /** Abonne un listener local à un topic (exact ou motif `préfixe.>`). */
  on(topic: string, cb: EventListener): () => void {
    let set = this.listeners.get(topic);
    if (!set) { set = new Set(); this.listeners.set(topic, set); }
    set.add(cb);
    return () => { set?.delete(cb); };
  }

  /** Dispatch interne : match motif (miroir de `topic_match` du noyau). */
  private dispatch(topic: string, payload: unknown, tsMs: number): void {
    for (const [pattern, set] of this.listeners) {
      if (pattern === topic || (pattern.endsWith('.>') && topic.startsWith(pattern.slice(0, -1)))) {
        for (const cb of set) {
          try { cb(topic, payload, tsMs); } catch (e) { console.error('[shell] listener error', topic, e); }
        }
      }
    }
  }

  // -------------------------------------------------------------------------
  // Boucle rAF (§5.2 : tick dans requestAnimationFrame, poll_outbox après)
  // -------------------------------------------------------------------------

  startLoop(): void {
    if (this.running || this.disposed) return;
    this.running = true;
    this.lastFrameTs = performance.now();
    const frame = (ts: number): void => {
      if (!this.running) return;
      const delta = ts - this.lastFrameTs;
      this.lastFrameTs = ts;
      this.perf.record(delta);
      this.opts.onFrame?.(delta);
      const workT0 = performance.now();
      const nowMs = performance.timeOrigin + performance.now();
      try {
        this.mod?.tick(nowMs);
        const outbox = this.mod?.poll_outbox();
        if (outbox) {
          const effects = JSON.parse(outbox) as HostEffect[];
          for (const eff of effects) this.handleEffect(eff);
        }
      } catch (e) {
        this.perfWork.record(performance.now() - workT0);
        this.handleTrap(e);
        return; // la boucle reprend dans recover()
      }
      this.perfWork.record(performance.now() - workT0);
      this.rafId = requestAnimationFrame(frame);
    };
    this.rafId = requestAnimationFrame(frame);
  }

  stopLoop(): void {
    this.running = false;
    if (this.rafId) cancelAnimationFrame(this.rafId);
    this.rafId = 0;
  }

  private handleEffect(eff: HostEffect): void {
    if (eff.type === 'event' && eff.topic) {
      this.dispatch(eff.topic, eff.payload, eff.ts_ms ?? 0);
      if (eff.topic === 'sys.ready' && this.bootReport && !this.ready) {
        this.ready = true;
        this.opts.onReady?.(this.bootReport);
      }
    } else if (eff.type === 'hostcall' && eff.call_id != null && eff.op) {
      void this.executeHostcall(eff.call_id, eff.op, eff.args ?? {});
    }
  }

  // -------------------------------------------------------------------------
  // Hostcalls (§5.3) — formes HostResult d'après `crates/kernel/src/mock.rs`
  // -------------------------------------------------------------------------

  private async executeHostcall(callId: number, op: string, args: Record<string, unknown>): Promise<void> {
    if (!this.mod) return;
    const complete = (result: Record<string, unknown>): void => {
      try { this.mod?.complete_hostcall(callId, JSON.stringify(result)); } catch (e) { console.error('[host] complete_hostcall', e); }
    };
    try {
      switch (op) {
        case 'storage.write': {
          const path = typeof args.path === 'string' ? args.path : 'snapshot';
          const data = b64ToBytes(String(args.data_b64 ?? ''));
          if (path === 'snapshot') {
            // Slots A/B + meta (politique hôte, §5.7.5). Le noyau ignore les slots.
            this.lastSnapshot = data;
            if (this.backend) {
              this.meta = await writeSnapshot(this.backend, data, this.meta ? this.meta.generation + 1 : 0);
            }
            complete({ bytes: data.length });
          } else if (this.backend) {
            await this.backend.write(path, data);
            complete({ bytes: data.length });
          } else {
            complete({ error: { code: 'EIO', message: 'stockage indisponible' } });
          }
          break;
        }
        case 'storage.read': {
          const path = typeof args.path === 'string' ? args.path : 'snapshot';
          if (this.backend) {
            const data = await this.backend.read(path);
            if (data) complete({ data_b64: bytesToB64(data), bytes: data.length });
            else complete({ error: { code: 'ENOENT', message: 'introuvable' } });
          } else {
            complete({ error: { code: 'ENOENT', message: 'stockage indisponible' } });
          }
          break;
        }
        case 'storage.list': {
          const prefix = typeof args.prefix === 'string' ? args.prefix : undefined;
          const entries = this.backend ? await this.backend.list(prefix) : [];
          complete({ entries });
          break;
        }
        case 'storage.delete': {
          const path = typeof args.path === 'string' ? args.path : 'snapshot';
          if (this.backend) await this.backend.delete(path);
          complete({});
          break;
        }
        case 'log.emit': {
          const level = String(args.level ?? 'info');
          const target = String(args.target ?? 'kernel');
          const message = String(args.message ?? '');
          const line = `[${target}] ${message}`;
          if (level === 'error') console.error(line);
          else if (level === 'warn') console.warn(line);
          else console.log(line);
          complete({});
          break;
        }
        case 'http.fetch': {
          // Concurrence ≤ 8 (§5.3) au-delà : EBUSY.
          if (this.httpInflight >= 8) {
            complete({ error: { code: 'EBUSY', message: 'concurrency http.fetch saturée (max 8)' } });
            break;
          }
          this.httpInflight++;
          try {
            const url = String(args.url ?? '');
            const method = String(args.method ?? 'GET');
            const headers = (args.headers ?? {}) as Record<string, string>;
            const timeoutMs = typeof args.timeout_ms === 'number' ? args.timeout_ms : 30000;
            const bodyB64 = typeof args.body_b64 === 'string' ? args.body_b64 : undefined;
            const ac = new AbortController();
            const timer = setTimeout(() => ac.abort(), timeoutMs);
            let resp: Response;
            try {
              resp = await fetch(url, {
                method,
                headers,
                body: bodyB64 ? b64ToBytes(bodyB64) : undefined,
                signal: ac.signal,
              });
            } catch {
              clearTimeout(timer);
              // Message sanitisé : jamais d'en-tête/Authorization dans l'erreur (§5.3).
              complete({ error: { code: ac.signal.aborted ? 'ETIMEDOUT' : 'EIO', message: 'requête réseau échouée' } });
              break;
            }
            clearTimeout(timer);
            const stream = args.stream === true;
            let text: string;
            if (stream && resp.body) {
              // Relais des octets bruts (SSE inclus) via progress_hostcall,
              // aucun parsing côté JS (§5.3).
              const reader = resp.body.getReader();
              const chunks: Uint8Array[] = [];
              for (;;) {
                const { done, value } = await reader.read();
                if (done) break;
                if (value) {
                  chunks.push(value);
                  try { this.mod?.progress_hostcall(callId, JSON.stringify({ chunk_b64: bytesToB64(value) })); } catch { /* instance morte */ }
                }
              }
              text = new TextDecoder().decode(concatChunks(chunks));
            } else {
              text = await resp.text();
            }
            let body: unknown;
            try { body = JSON.parse(text); } catch { body = text; }
            complete({ status: resp.status, body });
          } finally {
            this.httpInflight--;
          }
          break;
        }
        default:
          complete({ error: { code: 'ENOTSUP', message: `hostcall inconnu: ${op}` } });
      }
    } catch (e) {
      complete({ error: { code: 'EIO', message: 'hostcall échoué' } });
      console.error('[host] hostcall error', op, e);
    }
  }

  // -------------------------------------------------------------------------
  // Piège (§5.2 MUST 4) + rate limit
  // -------------------------------------------------------------------------

  private handleTrap(e: unknown): void {
    const now = Date.now();
    this.traps = this.traps.filter((t) => now - t.t < 10000);
    this.traps.push({ t: now });
    console.error('[host] piège noyau (RuntimeError JS)', e);
    this.stopLoop();
    if (this.traps.length > 3) {
      this.opts.onDegrade?.('Noyau instable : plus de 3 redémarrages en 10 s — interruption. Rechargez la page.');
      this.opts.onStatus?.('Noyau instable — rechargez la page');
      return;
    }
    void this.recover();
  }

  /** Recharge l'instance, boot avec le dernier snapshot valide (§5.2 MUST 4). */
  private async recover(): Promise<void> {
    try {
      this.opts.onStatus?.('Redémarrage du noyau…');
      const url = this.opts.moduleUrl ?? this.defaultModuleUrl();
      // Glue rechargé (query-bust) → nouvelle instance WASM ; init() refetch le .wasm.
      const mod = (await import(/* @vite-ignore */ `${url}?recover=${Date.now()}`)) as KernelModule;
      await mod.default();
      this.mod = mod;
      if (this.bootCfg) {
        const rep = JSON.parse(this.mod.boot(JSON.stringify(this.bootCfg), this.lastSnapshot)) as BootReport;
        this.bootReport = rep;
        for (const w of rep.warnings) this.opts.onWarning?.(w);
        if (!rep.ok) throw new Error(`boot de récupération refusé : ${rep.error?.code}`);
      }
      this.subscribeHostTopics();
      this.opts.onDegrade?.('Noyau redémarré après plantage (snapshot restauré).');
      this.startLoop();
    } catch (e) {
      console.error('[host] récupération impossible', e);
      this.opts.onStatus?.('Échec du redémarrage du noyau');
    }
  }

  // -------------------------------------------------------------------------
  // Helpers AppContext (fs au-dessus des syscalls)
  // -------------------------------------------------------------------------

  /** Lit un fichier texte entier (boucle fs_read jusqu'à eof). */
  async readTextFile(path: string): Promise<string> {
    const bytes = await this.readFileBytes(path);
    return new TextDecoder().decode(bytes);
  }

  async readFileBytes(path: string): Promise<Uint8Array> {
    const opened = this.syscall(0x20, { path, read: true });
    if (!opened.ok) throw sysErr(opened);
    const fd = (opened.data as { fd: number }).fd;
    const chunks: Uint8Array[] = [];
    let offset = 0;
    for (;;) {
      const r = this.syscall(0x21, { fd, offset, max: 65536 });
      if (!r.ok) { this.syscall(0x23, { fd }); throw sysErr(r); }
      const d = r.data as { data_b64: string; eof: boolean };
      const part = b64ToBytes(d.data_b64);
      if (part.length) chunks.push(part);
      offset += part.length;
      if (d.eof) break;
    }
    this.syscall(0x23, { fd });
    return concatChunks(chunks);
  }

  /** Écrit un fichier texte entier (open truncate + chunks fs_write 256 Kio). */
  async writeTextFile(path: string, content: string): Promise<void> {
    const opened = this.syscall(0x20, { path, write: true, create: true, truncate: true });
    if (!opened.ok) throw sysErr(opened);
    const fd = (opened.data as { fd: number }).fd;
    const data = new TextEncoder().encode(content);
    const CHUNK = 262144;
    for (let i = 0; i < data.length; i += CHUNK) {
      const part = data.subarray(i, i + CHUNK);
      const w = this.syscall(0x22, { fd, data_b64: bytesToB64(part) });
      if (!w.ok) { this.syscall(0x23, { fd }); throw sysErr(w); }
    }
    this.syscall(0x23, { fd });
  }

  /** Souscrit les topics bus qui n'arrivent qu'aux abonnés (ui.>, agent.>). */
  private subscribeHostTopics(): void {
    if (!this.mod) return;
    for (const pattern of ['ui.>', 'agent.>']) {
      const r = this.syscall(SC_BUS_SUBSCRIBE, { pattern, sink: 'host' });
      if (r.ok) this.subIds.push((r.data as { sub: number }).sub);
    }
  }
}

function sysErr(r: SysReply): Error {
  const err = (r as { ok: false; err: { code: number; name: string; message: string } }).err;
  const e = new Error(`${err.name}: ${err.message}`) as Error & { errno?: unknown };
  e.errno = err;
  return e;
}

function concatChunks(chunks: Uint8Array[]): Uint8Array {
  let total = 0;
  for (const c of chunks) total += c.length;
  const out = new Uint8Array(total);
  let off = 0;
  for (const c of chunks) { out.set(c, off); off += c.length; }
  return out;
}