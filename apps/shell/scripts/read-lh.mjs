// Lit le rapport Lighthouse JSON et imprime les scores clés.
import { readFileSync } from 'node:fs';
const r = JSON.parse(readFileSync('/var/home/David/.hermes/profiles/agent-engineer/cache/scratch/lh.json', 'utf8'));
console.log('perf score:', Math.round(r.categories.performance.score * 100));
console.log('FCP:', r.audits['first-contentful-paint']?.displayValue);
console.log('LCP:', r.audits['largest-contentful-paint']?.displayValue);
console.log('TBT:', r.audits['total-blocking-time']?.displayValue);
console.log('CLS:', r.audits['cumulative-layout-shift']?.displayValue);
console.log('Speed Index:', r.audits['speed-index']?.displayValue);
console.log('TTI:', r.audits['interactive']?.displayValue);