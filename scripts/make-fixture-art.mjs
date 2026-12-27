import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';

const root = path.resolve(import.meta.dirname, '..');
const require = createRequire(path.join(root, 'site', 'package.json'));
const { Resvg } = require('@resvg/resvg-js');

const outDir = path.join(root, '.shots', 'art');
fs.mkdirSync(outDir, { recursive: true });

// Minimal flat geometric SVG covers for fictional fixture albums/artists/playlists.
// Zero copyrighted artwork, zero gradients, zero purple-blue glow.
const covers = {
  water: ['#0E1E29', '#00E5FF', 'circle'],
  ferry: ['#101C24', '#38BDF8', 'bars'],
  oda: ['#1A1215', '#FF5C77', 'diag'],
  harbor: ['#11161F', '#9EA9BC', 'lines'],
  mikro: ['#171612', '#E2B45A', 'grid'],
  quiet: ['#141926', '#67E8F9', 'arch'],
  arcade: ['#0D1422', '#00E5FF', 'frame'],
  towers: ['#0F172A', '#38BDF8', 'blocks'],
  hills: ['#1A1510', '#F59E0B', 'steps'],
  rain: ['#0C1626', '#7DD3FC', 'drops'],
  lime: ['#131C14', '#4ADE80', 'rings'],
  ember: ['#1E1113', '#F97316', 'slash'],
  m_road: ['#0E131D', '#00E5FF', 'diag'],
  m_rain: ['#0D1824', '#38BDF8', 'bars'],
  m_kitchen: ['#171614', '#F59E0B', 'grid'],
  m_gym: ['#0F141C', '#00E5FF', 'slash'],
  m_late: ['#090D14', '#828FA4', 'frame'],
  p_vera: ['#0E1E29', '#00E5FF', 'circle'],
  p_ode: ['#1A1215', '#FF5C77', 'circle'],
  p_teo: ['#171612', '#F59E0B', 'circle'],
  p_kess: ['#11161F', '#9EA9BC', 'circle'],
  p_mint: ['#131C14', '#4ADE80', 'circle'],
  p_juno: ['#0D1422', '#38BDF8', 'circle'],
  badge: ['#0D111A', '#00E5FF', 'frame'],
  pod_city: ['#11161F', '#38BDF8', 'blocks'],
  pod_slow: ['#0E1820', '#67E8F9', 'lines'],
  book: ['#14151A', '#9EA9BC', 'steps'],
};

function makeSvg(bg, fg, motif) {
  let shape = '';
  switch (motif) {
    case 'circle':
      shape = `<circle cx="160" cy="160" r="82" fill="none" stroke="${fg}" stroke-width="10"/><circle cx="160" cy="160" r="24" fill="${fg}"/>`;
      break;
    case 'bars':
      shape = `<rect x="64" y="180" width="28" height="76" fill="${fg}"/><rect x="112" y="110" width="28" height="146" fill="${fg}"/><rect x="160" y="148" width="28" height="108" fill="${fg}"/><rect x="208" y="84" width="28" height="172" fill="${fg}"/>`;
      break;
    case 'diag':
      shape = `<polygon points="56,264 136,56 176,56 96,264" fill="${fg}"/><polygon points="152,264 232,56 264,56 184,264" fill="#F4F7FB" opacity="0.22"/>`;
      break;
    case 'lines':
      shape = `<rect x="48" y="84" width="224" height="12" fill="${fg}"/><rect x="48" y="128" width="176" height="12" fill="#F4F7FB" opacity="0.45"/><rect x="48" y="172" width="204" height="12" fill="#F4F7FB" opacity="0.3"/><rect x="48" y="216" width="140" height="12" fill="${fg}"/>`;
      break;
    case 'grid':
      shape = `<rect x="64" y="64" width="84" height="84" fill="${fg}"/><rect x="172" y="64" width="84" height="84" fill="#F4F7FB" opacity="0.2"/><rect x="64" y="172" width="84" height="84" fill="#F4F7FB" opacity="0.2"/><rect x="172" y="172" width="84" height="84" fill="none" stroke="${fg}" stroke-width="8"/>`;
      break;
    case 'arch':
      shape = `<rect x="84" y="160" width="152" height="100" fill="none" stroke="${fg}" stroke-width="10"/><rect x="128" y="96" width="64" height="164" fill="${fg}"/>`;
      break;
    case 'frame':
      shape = `<rect x="52" y="52" width="216" height="216" fill="none" stroke="${fg}" stroke-width="10"/><rect x="108" y="108" width="104" height="104" fill="${fg}"/>`;
      break;
    case 'blocks':
      shape = `<rect x="52" y="156" width="60" height="112" fill="#F4F7FB" opacity="0.25"/><rect x="128" y="92" width="60" height="176" fill="${fg}"/><rect x="204" y="132" width="60" height="136" fill="#F4F7FB" opacity="0.5"/>`;
      break;
    case 'steps':
      shape = `<rect x="48" y="200" width="224" height="64" fill="#F4F7FB" opacity="0.18"/><rect x="96" y="140" width="176" height="60" fill="${fg}"/><rect x="144" y="80" width="128" height="60" fill="#F4F7FB" opacity="0.45"/>`;
      break;
    case 'drops':
      shape = `<rect x="80" y="64" width="14" height="96" fill="${fg}"/><rect x="128" y="112" width="14" height="128" fill="#F4F7FB" opacity="0.35"/><rect x="176" y="52" width="14" height="148" fill="${fg}"/><rect x="224" y="96" width="14" height="112" fill="#F4F7FB" opacity="0.35"/>`;
      break;
    case 'rings':
      shape = `<rect x="58" y="58" width="204" height="204" rx="102" fill="none" stroke="${fg}" stroke-width="10"/><rect x="102" y="102" width="116" height="116" rx="58" fill="none" stroke="#F4F7FB" stroke-width="6" opacity="0.4"/><circle cx="160" cy="160" r="18" fill="${fg}"/>`;
      break;
    default:
      shape = `<polygon points="56,220 264,76 264,124 56,268" fill="${fg}"/><rect x="56" y="56" width="64" height="14" fill="#F4F7FB" opacity="0.6"/>`;
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 320" width="320" height="320"><rect width="320" height="320" fill="${bg}"/>${shape}</svg>`;
}

for (const [name, [bg, fg, motif]] of Object.entries(covers)) {
  const resvg = new Resvg(makeSvg(bg, fg, motif), { fitTo: { mode: 'width', value: 320 } });
  // Note: rust-glass image loader decodes by content magic bytes (PNG works for fixture `.jpg` extension too),
  // wait: save as PNG bytes under `.jpg` extension since fixture::image reads bytes straight into `image::load_from_memory`!
  fs.writeFileSync(path.join(outDir, `${name}.jpg`), resvg.render().asPng());
}
console.log(`Generated ${Object.keys(covers).length} geometric fixture covers in .shots/art/`);
