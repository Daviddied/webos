/** Debug boot : capture console, erreurs, état du DOM. */
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { join, extname } from 'node:path';
import { fileURLToPath } from 'node:url';
import puppeteer from 'puppeteer-core';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const DIST = join(ROOT, 'dist');
const PORT = 8796;
const MIME = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm' };
const CSP = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https:; img-src 'self' data:; object-src 'none'; base-uri 'none'";

const server = createServer(async (req, res) => {
  let p = (req.url ?? '/').split('?')[0];
  if (p === '/') p = '/index.html';
  try {
    const data = await readFile(join(DIST, p));
    res.writeHead(200, { 'Content-Type': MIME[extname(p)] ?? 'application/octet-stream', 'Content-Security-Policy': CSP });
    res.end(data);
  } catch { res.writeHead(404); res.end('nf'); }
});
await new Promise((r) => server.listen(PORT, '127.0.0.1', r));

const browser = await puppeteer.launch({
  executablePath: '/home/David/.local/bin/chromium',
  headless: 'new',
  args: ['--no-sandbox', '--disable-gpu'],
  defaultViewport: { width: 1440, height: 900 },
});
const page = await browser.newPage();
await page.evaluateOnNewDocument(() => {
  window.__errs = [];
  window.addEventListener('error', (e) => window.__errs.push({ msg: String(e.message), stack: String(e.error?.stack ?? '').slice(0, 1200) }));
  window.addEventListener('unhandledrejection', (e) => window.__errs.push({ msg: 'rejection: ' + String(e.reason), stack: String(e.reason?.stack ?? '').slice(0, 1200) }));
});
page.on('console', (m) => console.log(`[console.${m.type()}]`, m.text()));
page.on('pageerror', (e) => console.log('[pageerror]', String(e).slice(0, 500)));
page.on('requestfailed', (r) => console.log('[reqfail]', r.url(), r.failure()?.errorText));
page.on('response', (r) => { if (r.status() >= 400) console.log('[http', r.status() + ']', r.url()); });

await page.goto(`http://127.0.0.1:${PORT}/`, { waitUntil: 'domcontentloaded', timeout: 20000 });
await new Promise((r) => setTimeout(r, 3000));

const probe = await page.evaluate(async () => {
  try {
    const url = new URL('./', document.baseURI).href + 'kernel/webos_wasm.js';
    const m = await import(url);
    return { baseURI: document.baseURI, url, keys: Object.keys(m), abi: typeof m.abi_version, modUndef: m === undefined };
  } catch (e) {
    return { error: String(e), stack: String(e?.stack ?? '').slice(0, 600) };
  }
});
console.log('IMPORT PROBE:', JSON.stringify(probe, null, 2));
await new Promise((r) => setTimeout(r, 9000));

const state = await page.evaluate(() => ({
  hasWebos: typeof window.__webos !== 'undefined',
  bootStatus: document.getElementById('boot-status')?.textContent ?? '(absent)',
  bootHidden: document.getElementById('boot-screen')?.hidden ?? '(absent)',
  bootClass: document.getElementById('boot-screen')?.className ?? '',
  desktopHidden: document.getElementById('desktop')?.hidden ?? '(absent)',
  windows: document.querySelectorAll('.ds-window').length,
  locks: typeof navigator.locks !== 'undefined',
  opfs: !!(navigator.storage?.getDirectory),
}));
console.log('STATE:', JSON.stringify(state, null, 2));
const errs = await page.evaluate(() => window.__errs);
console.log('ERRS:', JSON.stringify(errs, null, 2));

await browser.close();
server.close();