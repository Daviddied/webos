#!/usr/bin/env node
/**
 * E2E headless de la démo webos (Chromium via puppeteer-core).
 *
 * Vérifie le cycle complet, sans clé API ni réseau (provider mock) :
 *  1. boot : l'OS est interactif en < 5 s (critère d'acceptation) ;
 *  2. terminal : `echo … > notes.md` crée un fichier dans le VFS ;
 *  3. assistant : « résume notes.md » → outil fs.read → résumé affiché ;
 *  4. confirmation : « crée un fichier recap.md … » → dialogue F-16 → accord →
 *     fichier réellement écrit (audit « confirmed ») ;
 *  5. captures d'écran dans docs/screenshots/.
 *
 * Usage : node scripts/e2e.mjs   (après ./scripts/build.sh)
 * Env : CHROME_PATH (défaut : chromium local ou /usr/bin/google-chrome).
 */
import { mkdir } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import puppeteer from 'puppeteer-core';
import { startServer } from './serve.mjs';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const SHOTS = join(ROOT, '..', '..', 'docs', 'screenshots');
const PORT = Number(process.env.E2E_PORT ?? 8796);

function findChrome() {
  const candidates = [
    process.env.CHROME_PATH,
    process.env.PUPPETEER_EXECUTABLE_PATH,
    '/usr/bin/google-chrome',
    '/usr/bin/google-chrome-stable',
    '/usr/bin/chromium',
    '/usr/bin/chromium-browser',
    '/home/David/.local/bin/chromium',
  ].filter(Boolean);
  for (const c of candidates) if (existsSync(c)) return c;
  throw new Error('Chromium introuvable — définir CHROME_PATH');
}

const results = [];
function check(name, ok, detail = '') {
  results.push({ name, ok, detail });
  console.log(`${ok ? 'PASS' : 'FAIL'} — ${name}${detail ? ` (${detail})` : ''}`);
}

// DEMO_URL permet de rejouer l'E2E contre une URL déployée (ex. GitHub Pages).
const DEMO_URL = process.env.DEMO_URL;
const { server } = DEMO_URL ? { server: { close() {} } } : await startServer({ port: PORT });
const BASE = DEMO_URL ?? `http://127.0.0.1:${PORT}/`;
await mkdir(SHOTS, { recursive: true });
let browser;
try {
  browser = await puppeteer.launch({
    executablePath: findChrome(),
    headless: true,
    args: ['--no-sandbox', '--disable-gpu', '--disable-dev-shm-usage', '--window-size=1440,900'],
    defaultViewport: { width: 1440, height: 900 },
  });
  const page = await browser.newPage();
  const consoleErrors = [];
  page.on('console', (m) => { if (m.type() === 'error') consoleErrors.push(m.text()); });
  page.on('pageerror', (e) => consoleErrors.push(String(e)));

  // ---- 1. Boot --------------------------------------------------------------
  const t0 = Date.now();
  await page.goto(BASE, { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => !!window.__webos && document.getElementById('desktop')?.hidden === false,
    { timeout: 10000 },
  );
  const bootMs = Date.now() - t0;
  check('boot : OS interactif < 5 s', bootMs < 5000, `${bootMs} ms`);
  await page.screenshot({ path: join(SHOTS, 'e2e-01-boot.png') });

  // ---- 2. Terminal : créer notes.md ----------------------------------------
  await page.waitForSelector('.term__input', { timeout: 5000 });
  await page.focus('.term__input');
  const cmds = [
    'echo "# Plan de projet : demo webos" > notes.md',
    'echo "- objectif : montrer le cycle fichier + agent" >> notes.md',
    'echo "- livrable : URL publique" >> notes.md',
  ];
  for (const c of cmds) {
    await page.type('.term__input', c, { delay: 2 });
    await page.keyboard.press('Enter');
  }
  await page.waitForFunction(async () => {
    try { return (await window.__webos.host.readTextFile('/home/user/notes.md')).includes('URL publique'); }
    catch { return false; }
  }, { timeout: 5000 });
  const fileContent = await page.evaluate(() => window.__webos.host.readTextFile('/home/user/notes.md'));
  check('terminal : notes.md créé dans le VFS', fileContent.includes('Plan de projet'), `${fileContent.length} o`);
  await page.screenshot({ path: join(SHOTS, 'e2e-02-terminal.png') });

  // ---- 3. Assistant : résumer notes.md -------------------------------------
  await page.keyboard.down('Control');
  await page.keyboard.press('/');
  await page.keyboard.up('Control');
  await page.waitForSelector('.assistant-drawer .ad-input', { timeout: 5000 });
  await page.waitForSelector('.assistant-drawer .ad-state[data-state="idle"]', { timeout: 5000 });
  await page.type('.assistant-drawer .ad-input', 'résume notes.md', { delay: 2 });
  await page.click('.assistant-drawer .ad-send');
  await page.waitForFunction(
    () => [...document.querySelectorAll('.assistant-drawer .ad-assistant .ad-text')].some((e) =>
      e.textContent?.includes('Résumé')),
    { timeout: 10000 },
  );
  const summaryText = await page.evaluate(() =>
    [...document.querySelectorAll('.assistant-drawer .ad-assistant .ad-text')].map((e) => e.textContent).join(' | '));
  const toolName = await page.evaluate(() => document.querySelector('.assistant-drawer .ad-tool-name')?.textContent ?? '');
  check('assistant : résume notes.md (outil fs.read, sans confirmation)', summaryText.includes('Plan de projet') && toolName === 'fs.read', summaryText.slice(0, 120));
  await page.screenshot({ path: join(SHOTS, 'e2e-03-assistant-resume.png') });

  // ---- 4. Création par l'agent + confirmation F-16 -------------------------
  await page.waitForFunction(
    () => document.querySelector('.assistant-drawer .ad-state')?.getAttribute('data-state') === 'idle',
    { timeout: 5000 },
  );
  await page.type('.assistant-drawer .ad-input', 'crée un fichier recap.md avec deux idees', { delay: 2 });
  await page.click('.assistant-drawer .ad-send');
  await page.waitForSelector('.ds-modal-backdrop:not([hidden]) .ds-btn--danger', { timeout: 10000 });
  await page.screenshot({ path: join(SHOTS, 'e2e-04-confirmation.png') });
  await page.click('.ds-modal-backdrop:not([hidden]) .ds-btn--danger');
  await page.waitForFunction(
    () => [...document.querySelectorAll('.assistant-drawer .ad-assistant .ad-text')].some((e) =>
      e.textContent?.includes("C'est fait")),
    { timeout: 10000 },
  );
  const recap = await page.evaluate(async () => {
    try { return await window.__webos.host.readTextFile('/home/user/recap.md'); } catch { return null; }
  });
  check('confirmation F-16 : recap.md écrit après accord', !!recap && recap.includes('recap.md'), recap ? `${recap.length} o` : 'absent');
  await page.screenshot({ path: join(SHOTS, 'e2e-05-fichier-cree.png') });

  // ---- 5. Hygiène -----------------------------------------------------------
  const csp = await page.evaluate(() => document.querySelector('meta[http-equiv="Content-Security-Policy"]')?.getAttribute('content') ?? '');
  check('CSP : wasm-unsafe-eval présent (sinon WASM bloqué)', csp.includes("'wasm-unsafe-eval'") && csp.includes("connect-src 'self' https:"), '');
  check('aucune erreur console', consoleErrors.length === 0, consoleErrors.slice(0, 3).join(' ; '));

  const failed = results.filter((r) => !r.ok);
  console.log(`\nE2E : ${results.length - failed.length}/${results.length} PASS`);
  if (failed.length) {
    console.error('ÉCHECS :', failed.map((f) => f.name).join(', '));
    process.exitCode = 1;
  }
} catch (e) {
  console.error('E2E erreur fatale :', e);
  process.exitCode = 1;
} finally {
  if (browser) await browser.close();
  server.close();
}
