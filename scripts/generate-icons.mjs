import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';

const root = path.resolve(import.meta.dirname, '..');
const require = createRequire(path.join(root, 'site', 'package.json'));
const { Resvg } = require('@resvg/resvg-js');

const brandDir = path.join(root, 'assets', 'brand');
const assetsDir = path.join(root, 'assets');
const siteBrandDir = path.join(root, 'site', 'public', 'brand');
fs.mkdirSync(siteBrandDir, { recursive: true });

function renderPng(svgPath, width) {
  const svg = fs.readFileSync(svgPath, 'utf8');
  const resvg = new Resvg(svg, {
    fitTo: { mode: 'width', value: width },
    background: 'rgba(0, 0, 0, 0)',
  });
  return resvg.render().asPng();
}

function buildIco(entries) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0); // reserved
  header.writeUInt16LE(1, 2); // type 1 = icon
  header.writeUInt16LE(entries.length, 4);

  const dir = Buffer.alloc(16 * entries.length);
  let offset = 6 + dir.length;
  for (let i = 0; i < entries.length; i++) {
    const { size, data } = entries[i];
    const base = i * 16;
    dir.writeUInt8(size >= 256 ? 0 : size, base + 0);
    dir.writeUInt8(size >= 256 ? 0 : size, base + 1);
    dir.writeUInt8(0, base + 2);
    dir.writeUInt8(0, base + 3);
    dir.writeUInt16LE(1, base + 4);
    dir.writeUInt16LE(32, base + 6);
    dir.writeUInt32LE(data.length, base + 8);
    dir.writeUInt32LE(offset, base + 12);
    offset += data.length;
  }
  return Buffer.concat([header, dir, ...entries.map((e) => e.data)]);
}

const markSvg = path.join(brandDir, 'logo-mark.svg');
const logoSvg = path.join(brandDir, 'logo.svg');
const wordmarkSvg = path.join(brandDir, 'wordmark.svg');

const sizes = [16, 24, 32, 48, 64, 128, 256];
const icoEntries = sizes.map((size) => ({ size, data: renderPng(markSvg, size) }));
fs.writeFileSync(path.join(assetsDir, 'atexmusic.ico'), buildIco(icoEntries));

// Master PNG app icons
fs.writeFileSync(path.join(assetsDir, 'icon-1024.png'), renderPng(markSvg, 1024));
fs.writeFileSync(path.join(assetsDir, 'logo-256.png'), renderPng(markSvg, 256));
fs.writeFileSync(path.join(assetsDir, 'icon-64.png'), renderPng(markSvg, 64));

// Copy SVGs and key PNGs for marketing site + OG preview
for (const file of fs.readdirSync(brandDir)) {
  if (file.endsWith('.svg')) {
    fs.copyFileSync(path.join(brandDir, file), path.join(siteBrandDir, file));
  }
}
fs.writeFileSync(path.join(root, 'site', 'public', 'favicon.ico'), buildIco([16, 32, 48].map((size) => ({ size, data: renderPng(markSvg, size) }))));
fs.writeFileSync(path.join(siteBrandDir, 'logo-preview.png'), renderPng(logoSvg, 848));
fs.writeFileSync(path.join(siteBrandDir, 'wordmark-preview.png'), renderPng(wordmarkSvg, 624));
fs.writeFileSync(path.join(siteBrandDir, 'icon-16.png'), renderPng(markSvg, 16));
fs.writeFileSync(path.join(siteBrandDir, 'icon-32.png'), renderPng(markSvg, 32));
fs.writeFileSync(path.join(siteBrandDir, 'icon-256.png'), renderPng(markSvg, 256));

console.log('Generated atexmusic.ico, icon-1024.png, logo-256.png, icon-64.png, and site brand assets.');
