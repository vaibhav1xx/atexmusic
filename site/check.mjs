import fs from 'node:fs';
import path from 'node:path';

const dist = path.join(import.meta.dirname, 'dist');
function walk(d) {
  const out = [];
  for (const e of fs.readdirSync(d, { withFileTypes: true })) {
    const p = path.join(d, e.name);
    if (e.isDirectory()) out.push(...walk(p));
    else out.push(p);
  }
  return out;
}

const htmlFiles = walk(dist).filter((f) => f.endsWith('.html'));
const banned = [
  'lorem ipsum',
  'testimonial',
  'coming soon',
  'app store',
  'google play',
  'lucide',
  'space grotesk',
  'instrument serif',
  'inter,',
  '\u2014',
];

let errors = 0;
const skipScreenshots = process.argv.includes('--allow-pending-shots');

for (const f of htmlFiles) {
  const txt = fs.readFileSync(f, 'utf8');
  const rel = path.relative(dist, f);
  const low = txt.toLowerCase();
  for (const b of banned) {
    if (low.includes(b)) {
      console.log('WARN', rel, 'contains', JSON.stringify(b));
      errors++;
    }
  }
  if (/\sstyle\s*=/i.test(txt)) {
    console.log('ERR inline style in', rel);
    errors++;
  }
  const withoutAttribution = txt
    .replaceAll('built upon Mystify and Rustify', '')
    .replaceAll('Mystify 0.8.2', '')
    .replaceAll('Mystify contributors', '');
  if (/\bMystify\b/.test(withoutAttribution)) {
    console.log('WARN unexpected Mystify ref in', rel);
    errors++;
  }
  const hrefs = [...txt.matchAll(/(?:href|src)="([^"]+)"/g)].map((m) => m[1]);
  for (const h of hrefs) {
    if (h.startsWith('http') || h.startsWith('#') || h.startsWith('mailto:')) continue;
    if (skipScreenshots && h.startsWith('/screenshots/')) continue;
    const clean = h.split('#')[0].split('?')[0];
    const target = clean === '/' ? path.join(dist, 'index.html') : path.join(dist, clean.replace(/^\//, ''));
    const ok = fs.existsSync(target) || fs.existsSync(path.join(target, 'index.html'));
    if (!ok) {
      console.log('BROKEN', rel, '->', h);
      errors++;
    }
  }
}

const css = fs.readFileSync(path.join(dist, 'assets', 'styles.css'), 'utf8');
if (/linear-gradient|radial-gradient/i.test(css)) {
  console.log('WARN CSS contains gradient');
  errors++;
}
if (/backdrop-filter/i.test(css)) {
  console.log('WARN CSS contains backdrop-filter');
  errors++;
}

console.log(`Checked ${htmlFiles.length} HTML files + styles.css. Issues: ${errors}`);
if (errors > 0) process.exit(1);
