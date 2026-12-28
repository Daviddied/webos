#!/usr/bin/env node
/**
 * Vérification des budgets §6.4 (cibles + seuils d'échec) sur apps/shell/dist.
 * Usage : node scripts/budget.mjs [--json]
 * Sort en code 1 si un seuil d'échec est dépassé.
 */
import { readdir, readFile, stat } from 'node:fs/promises';
import { join, extname, relative } from 'node:path';
import { gzipSync } from 'node:zlib';
import { fileURLToPath } from 'node:url';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const DIST = process.env.WEBOS_DIST ?? join(ROOT, 'apps', 'shell', 'dist');
const KIB = 1024;
const MIO = 1024 * KIB;

async function walk(dir) {
  const out = [];
  for (const e of await readdir(dir, { withFileTypes: true })) {
    const p = join(dir, e.name);
    if (e.isDirectory()) out.push(...(await walk(p)));
    else out.push(p);
  }
  return out;
}

const files = await walk(DIST);
const rows = [];
for (const f of files.sort()) {
  const buf = await readFile(f);
  rows.push({
    path: relative(DIST, f),
    raw: buf.length,
    gzip: gzipSync(buf, { level: 9 }).length,
  });
}

const sum = (pred) => rows.filter((r) => pred(r.path)).reduce((a, r) => ({ raw: a.raw + r.raw, gzip: a.gzip + r.gzip }), { raw: 0, gzip: 0 });
const shell = sum((p) => p.startsWith('assets/'));
const wasm = sum((p) => p.endsWith('.wasm'));
const kernelJs = sum((p) => p.endsWith('webos_wasm.js'));
const html = sum((p) => p.endsWith('.html'));
const total = { raw: shell.raw + wasm.raw + kernelJs.raw + html.raw, gzip: shell.gzip + wasm.gzip + kernelJs.gzip + html.gzip };

const checks = [
  { name: 'wasm brut', v: wasm.raw, target: 1.5 * MIO, fail: 2.0 * MIO },
  { name: 'wasm gzip', v: wasm.gzip, target: 600 * KIB, fail: 800 * KIB },
  { name: 'bundle shell gzip (JS+CSS)', v: shell.gzip, target: 250 * KIB, fail: 400 * KIB },
  { name: 'total premier chargement (gzip)', v: total.gzip, target: 1.1 * MIO, fail: 1.6 * MIO },
];

let failed = false;
const fmt = (n) => `${n.toLocaleString('fr-FR')} o (${(n / KIB).toFixed(1)} Kio)`;
for (const c of checks) {
  const status = c.v > c.fail ? 'FAIL' : c.v > c.target ? 'WARN' : 'OK';
  if (status === 'FAIL') failed = true;
  console.log(`${status.padEnd(4)} ${c.name} : ${fmt(c.v)} — cible ≤ ${fmt(c.target)}, échec > ${fmt(c.fail)}`);
}
console.log('Détail :');
for (const r of rows.filter((r) => !r.path.startsWith('assets/') || true)) {
  console.log(`  ${r.path.padEnd(40)} ${String(r.raw).padStart(8)} o  gzip ${String(r.gzip).padStart(7)} o`);
}
if (process.argv.includes('--json')) {
  console.log(JSON.stringify({ checks, files: rows }, null, 2));
}
if (failed) {
  console.error('\nBudget §6.4 DÉPASSÉ (seuil d’échec).');
  process.exit(1);
}
console.log('\nBudgets §6.4 : OK');
