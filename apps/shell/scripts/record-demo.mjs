#!/usr/bin/env node
/**
 * Démo scriptée de 60 secondes → GIF + MP4 (docs/demo/).
 *
 * Scénario (provider mock, aucune clé API, aucun réseau) :
 *   boot → terminal → créer notes.md → ouvrir l'assistant → « résume notes.md »
 *   → création recap.md par l'agent → confirmation F-16 → accord → journal.
 *
 * Capture : CDP Page.startScreencast (frames JPEG horodatées) puis ffmpeg.
 * Usage : node apps/shell/scripts/record-demo.mjs   (après ./scripts/build.sh)
 * Env : CHROME_PATH, FFMPEG (défaut ffmpeg).
 */
import { mkdir, writeFile, rm } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import puppeteer from 'puppeteer-core';
import { startServer } from './serve.mjs';

const ROOT = fileURLToPath(new URL('../../..', import.meta.url));
const OUT = join(ROOT, 'docs', 'demo');
const FRAMES = join(OUT, 'frames');
const PORT = Number(process.env.DEMO_PORT ?? 8799);
const FFMPEG = process.env.FFMPEG ?? 'ffmpeg';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function findChrome() {
  for (const c of [
    process.env.CHROME_PATH,
    '/usr/bin/google-chrome', '/usr/bin/google-chrome-stable',
    '/usr/bin/chromium', '/usr/bin/chromium-browser',
    '/home/David/.local/bin/chromium',
  ].filter(Boolean)) if (existsSync(c)) return c;
  throw new Error('Chromium introuvable — définir CHROME_PATH');
}

await mkdir(FRAMES, { recursive: true });
for (const f of await import('node:fs/promises').then((m) => m.readdir(FRAMES))) {
  await rm(join(FRAMES, f), { force: true });
}

const { server } = await startServer({ port: PORT });
const browser = await puppeteer.launch({
  executablePath: findChrome(),
  headless: true,
  args: ['--no-sandbox', '--disable-gpu', '--disable-dev-shm-usage', '--window-size=1280,800', '--hide-scrollbars'],
  defaultViewport: { width: 1280, height: 800 },
});
const page = await browser.newPage();

// --- Capture CDP screencast ---
const cdp = await page.createCDPSession();
const frames = [];
cdp.on('Page.screencastFrame', async (ev) => {
  const idx = frames.length;
  const file = join(FRAMES, `f${String(idx).padStart(5, '0')}.jpg`);
  await writeFile(file, Buffer.from(ev.data, 'base64'));
  frames.push({ file, ts: ev.metadata.timestamp });
  try { await cdp.send('Page.screencastFrameAck', { sessionId: ev.sessionId }); } catch { /* fin */ }
});
await cdp.send('Page.startScreencast', { format: 'jpeg', quality: 82, everyNthFrame: 1 });

const hold = async (ms) => { await sleep(ms); };
const clickSelector = async (sel) => { await page.waitForSelector(sel, { timeout: 8000 }); await page.click(sel); };

const t0 = Date.now();
// 1. Boot (0-5 s)
await page.goto(`http://127.0.0.1:${PORT}/`, { waitUntil: 'domcontentloaded' });
await page.waitForFunction(() => !!window.__webos && document.getElementById('desktop')?.hidden === false, { timeout: 10000 });
await hold(7000);

// 2. Terminal : création de notes.md (5-16 s)
await clickSelector('.term__input');
for (const c of [
  'echo "# Plan de projet : demo webos" > notes.md',
  'echo "- objectif : montrer le cycle fichier + agent" >> notes.md',
  'echo "- livrable : URL publique" >> notes.md',
  'cat notes.md',
]) {
  await page.type('.term__input', c, { delay: 28 });
  await page.keyboard.press('Enter');
  await hold(900);
}
await hold(2500);

// 3. Ouvrir l'assistant (16-19 s) — clic sur l'icône du dock
await page.keyboard.press('Escape');
await page.evaluate(() => {
  const btns = [...document.querySelectorAll('.ds-dock button, .ds-dock [role="button"]')];
  const b = btns.find((x) => (x.getAttribute('aria-label') ?? '').toLowerCase().includes('assistant'));
  b?.click();
});
await page.waitForSelector('.assistant-drawer .ad-input', { timeout: 8000 });
await page.waitForSelector('.assistant-drawer .ad-state[data-state="idle"]', { timeout: 8000 });
await hold(3500);

// 4. « résume notes.md » (19-30 s)
await page.type('.assistant-drawer .ad-input', 'résume notes.md', { delay: 60 });
await hold(500);
await clickSelector('.assistant-drawer .ad-send');
await page.waitForFunction(
  () => [...document.querySelectorAll('.assistant-drawer .ad-assistant .ad-text')].some((e) => e.textContent?.includes('Résumé')),
  { timeout: 10000 },
);
await hold(6500);

// 5. Agent crée un fichier → confirmation F-16 (30-48 s)
await page.waitForFunction(() => document.querySelector('.assistant-drawer .ad-state')?.getAttribute('data-state') === 'idle', { timeout: 6000 });
await page.type('.assistant-drawer .ad-input', 'crée un fichier recap.md avec deux idees', { delay: 60 });
await hold(500);
await clickSelector('.assistant-drawer .ad-send');
await page.waitForSelector('.ds-modal-backdrop:not([hidden]) .ds-btn--danger', { timeout: 10000 });
await hold(5500);
await clickSelector('.ds-modal-backdrop:not([hidden]) .ds-btn--danger');
await page.waitForFunction(
  () => [...document.querySelectorAll('.assistant-drawer .ad-assistant .ad-text')].some((e) => e.textContent?.includes("C'est fait")),
  { timeout: 10000 },
);
await hold(4500);

// 6. Journal d'audit (48-56 s)
await clickSelector('.assistant-drawer .ad-tab-audit');
await hold(8000);

// 7. Retour conversation + vue finale (56-60 s)
await clickSelector('.assistant-drawer .ad-tab-chat');
await hold(6000);
const elapsed = (Date.now() - t0) / 1000;

await cdp.send('Page.stopScreencast');
await browser.close();
server.close();

if (frames.length === 0) throw new Error('aucune frame capturée');
const total = frames[frames.length - 1].ts - frames[0].ts;
console.log(`Démo enregistrée : ${frames.length} frames, ${elapsed.toFixed(1)} s (durée capture ${total.toFixed(1)} s)`);

// --- ffmpeg : concat avec durées réelles (timestamps CDP en secondes) ---
const lines = ['ffconcat version 1.0'];
for (let i = 0; i < frames.length; i++) {
  const dur = i + 1 < frames.length ? Math.max(0.01, frames[i + 1].ts - frames[i].ts) : 1.0;
  lines.push(`file '${frames[i].file.replace(/'/g, "'\\''")}'`, `duration ${dur.toFixed(3)}`);
}
lines.push(`file '${frames[frames.length - 1].file}'`);
const listFile = join(OUT, 'frames.ffconcat');
await writeFile(listFile, lines.join('\n'));

const mp4 = join(OUT, 'webos-demo.mp4');
const gif = join(OUT, 'webos-demo.gif');
execFileSync(FFMPEG, [
  '-y', '-f', 'concat', '-safe', '0', '-i', listFile,
  '-vf', 'fps=24,format=yuv420p', '-c:v', 'libx264', '-preset', 'medium', '-crf', '23', '-movflags', '+faststart', mp4,
], { stdio: 'inherit' });

execFileSync(FFMPEG, [
  '-y', '-f', 'concat', '-safe', '0', '-i', listFile,
  '-vf', 'fps=10,scale=960:-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=128[p];[s1][p]paletteuse=dither=bayer:bayer_scale=4',
  '-loop', '0', gif,
], { stdio: 'inherit' });

await rm(listFile, { force: true });
for (const f of await import('node:fs/promises').then((m) => m.readdir(FRAMES))) {
  await rm(join(FRAMES, f), { force: true });
}
await rm(FRAMES, { recursive: true, force: true });
console.log(`OK — ${mp4} et ${gif}`);
