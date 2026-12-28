#!/usr/bin/env node
/**
 * Serveur statique local/production de la démo webos.
 * Usage : node scripts/serve.mjs [port]   (défaut 4173, DIST surchargeable via WEBOS_DIST)
 *
 * En-têtes servis (identiques à public/_headers pour Cloudflare Pages) :
 *  - Content-Security-Policy : cf. ARCHITECTURE.md §5.3 / §7.2.2 ;
 *  - PAS de COOP/COEP : v1 mono-thread, aucun SharedArrayBuffer (ADR-005) ;
 *  - X-Content-Type-Options, Referrer-Policy, Permissions-Policy.
 */
import { createServer } from 'node:http';
import { readFile, stat } from 'node:fs/promises';
import { join, extname, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = fileURLToPath(new URL('../../..', import.meta.url));
const DIST = process.env.WEBOS_DIST ?? join(ROOT, 'apps', 'shell', 'dist');
const PORT = Number(process.argv[2] ?? process.env.PORT ?? 4173);

export const CSP =
  "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https:; img-src 'self' data:; object-src 'none'; base-uri 'none'";

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.wasm': 'application/wasm',
  '.json': 'application/json',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.gif': 'image/gif',
  '.mp4': 'video/mp4',
  '.webm': 'video/webm',
  '.ico': 'image/x-icon',
  '.txt': 'text/plain; charset=utf-8',
};

export function securityHeaders(pathname) {
  const hashed = pathname.startsWith('/assets/');
  return {
    'Content-Security-Policy': CSP,
    'X-Content-Type-Options': 'nosniff',
    'Referrer-Policy': 'no-referrer',
    'Permissions-Policy': 'camera=(), microphone=(), geolocation=()',
    'Cache-Control': hashed
      ? 'public, max-age=31536000, immutable'
      : 'no-cache',
  };
}

export function startServer({ dist = DIST, port = PORT, host = '127.0.0.1' } = {}) {
  const server = createServer(async (req, res) => {
    let p = decodeURIComponent((req.url ?? '/').split('?')[0]);
    if (p === '/') p = '/index.html';
    const safe = normalize(p).replace(/^([.]{2}[/\\])+/, '');
    let file = join(dist, safe);
    try {
      const st = await stat(file);
      if (st.isDirectory()) file = join(file, 'index.html');
      const data = await readFile(file);
      res.writeHead(200, {
        'Content-Type': MIME[extname(file)] ?? 'application/octet-stream',
        ...securityHeaders(p),
      });
      res.end(data);
    } catch {
      res.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8' });
      res.end('not found');
    }
  });
  return new Promise((resolve) => {
    server.listen(port, host, () => resolve({ server, port, dist }));
  });
}

if (process.argv[1] && fileURLToPath(import.meta.url) === normalize(process.argv[1])) {
  const { port } = await startServer();
  console.log(`webos — http://localhost:${port} (dist: ${DIST})`);
}
