import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';

const siteRoot = import.meta.dirname;
const repoRoot = path.resolve(siteRoot, '..');
const srcPages = path.join(siteRoot, 'src', 'pages');
const publicDir = path.join(siteRoot, 'public');
const distDir = path.join(siteRoot, 'dist');
const fontsSrc = path.join(repoRoot, 'assets', 'fonts');
const version = (() => {
  const toml = fs.readFileSync(path.join(repoRoot, 'Cargo.toml'), 'utf8');
  const m = /^version\s*=\s*"([^"]+)"/m.exec(toml);
  return m ? m[1] : '0.8.2';
})();

const BASE_URL = 'https://atexmusic.pages.dev';
const REPO_URL = 'https://github.com/vaibhav1xx/atexmusic';
const RELEASE_URL = `${REPO_URL}/releases/tag/v${version}`;
const RELEASE_DOWNLOAD_URL = `${REPO_URL}/releases/download/v${version}`;

const NAV = [
  { href: '/', label: 'Overview' },
  { href: '/features', label: 'Features' },
  { href: '/download', label: 'Download' },
  { href: '/security', label: 'Security' },
  { href: '/changelog', label: 'Changelog' },
];

const FOOTER_PRODUCT = [
  { href: '/', label: 'Overview' },
  { href: '/features', label: 'Features' },
  { href: '/download', label: 'Download for Windows' },
  { href: '/changelog', label: 'Changelog' },
  { href: '/contact', label: 'Contact & Support' },
];

const FOOTER_LEGAL = [
  { href: '/privacy', label: 'Privacy Policy' },
  { href: '/terms', label: 'Terms of Use' },
  { href: '/cookies', label: 'Cookies' },
  { href: '/accessibility', label: 'Accessibility' },
  { href: '/licenses', label: 'Licenses' },
  { href: '/security', label: 'Security' },
];

function escapeHtml(s) {
  return s
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

function parseFrontmatter(raw) {
  const m = /^---\r?\n([\s\S]*?)\r?\n---\r?\n([\s\S]*)$/.exec(raw);
  if (!m) return { meta: {}, body: raw };
  const meta = {};
  for (const line of m[1].split(/\r?\n/)) {
    const idx = line.indexOf(':');
    if (idx === -1) continue;
    meta[line.slice(0, idx).trim()] = line.slice(idx + 1).trim();
  }
  return { meta, body: m[2] };
}

function renderLinks(items, currentPath) {
  return items
    .map((item) => {
      const active = currentPath === item.href ? ' aria-current="page" class="active"' : '';
      return `<li><a href="${item.href}"${active}>${escapeHtml(item.label)}</a></li>`;
    })
    .join('\n          ');
}

function renderLayout({ title, description, routePath, body }) {
  const canonical = `${BASE_URL}${routePath === '/' ? '/' : routePath}`;
  const fullTitle = routePath === '/' ? title : `${title} | AteX Music`;
  const processedBody = body
    .replaceAll('{{VERSION}}', escapeHtml(version))
    .replaceAll('{{REPO_URL}}', REPO_URL)
    .replaceAll('{{RELEASE_URL}}', RELEASE_URL)
    .replaceAll('{{RELEASE_DOWNLOAD_URL}}', RELEASE_DOWNLOAD_URL)
    .replaceAll('{{BASE_URL}}', BASE_URL);

  return `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${escapeHtml(fullTitle)}</title>
  <meta name="description" content="${escapeHtml(description)}">
  <link rel="canonical" href="${escapeHtml(canonical)}">
  <link rel="icon" href="/favicon.ico" sizes="any">
  <link rel="icon" href="/brand/logo-mark.svg" type="image/svg+xml">
  <meta property="og:title" content="${escapeHtml(fullTitle)}">
  <meta property="og:description" content="${escapeHtml(description)}">
  <meta property="og:type" content="website">
  <meta property="og:url" content="${escapeHtml(canonical)}">
  <meta property="og:image" content="${BASE_URL}/brand/icon-256.png">
  <meta name="theme-color" content="#07090E">
  <link rel="stylesheet" href="/assets/styles.css">
</head>
<body>
  <a class="skip-link" href="#main">Skip to main content</a>
  <header class="site-header">
    <div class="container header-inner">
      <a class="brand" href="/" aria-label="AteX Music home">
        <img src="/brand/logo-mark.svg" alt="" width="28" height="28">
        <span class="brand-name">AteX Music</span>
      </a>
      <button class="nav-toggle" type="button" aria-expanded="false" aria-controls="site-nav" aria-label="Toggle navigation">Menu</button>
      <nav id="site-nav" class="site-nav" aria-label="Primary">
        <ul>
          ${renderLinks(NAV, routePath)}
        </ul>
      </nav>
      <a class="btn btn-primary btn-sm header-cta" href="/download">Windows x64</a>
    </div>
  </header>
  <main id="main">
${processedBody}
  </main>
  <footer class="site-footer">
    <div class="container footer-grid">
      <div class="footer-brand">
        <a class="brand" href="/">
          <img src="/brand/logo-mark.svg" alt="" width="24" height="24">
          <span class="brand-name">AteX Music</span>
        </a>
        <p class="muted">Native Windows PC desktop music player built in Rust. Local-first storage, sandboxed extensions, zero telemetry.</p>
        <p class="mono small muted">Version ${escapeHtml(version)} &middot; Windows 10/11 (x64)</p>
      </div>
      <div>
        <h2>Product</h2>
        <ul class="footer-links">
          ${FOOTER_PRODUCT.map((i) => `<li><a href="${i.href}">${escapeHtml(i.label)}</a></li>`).join('\n          ')}
        </ul>
      </div>
      <div>
        <h2>Legal &amp; Trust</h2>
        <ul class="footer-links">
          ${FOOTER_LEGAL.map((i) => `<li><a href="${i.href}">${escapeHtml(i.label)}</a></li>`).join('\n          ')}
        </ul>
      </div>
      <div>
        <h2>Source</h2>
        <ul class="footer-links">
          <li><a href="${REPO_URL}">GitHub Repository</a></li>
          <li><a href="${REPO_URL}/releases">Windows Releases</a></li>
          <li><a href="${REPO_URL}/issues">Issue Tracker</a></li>
        </ul>
      </div>
    </div>
    <div class="container footer-bottom">
      <p class="muted small">AteX Music is an independent open-source project licensed under MIT, built upon Mystify and Rustify. Not affiliated with, endorsed by, or sponsored by Spotify AB. Spotify is a trademark of Spotify AB.</p>
      <p class="muted small">No cookies, no analytics, no tracking scripts on this website.</p>
    </div>
  </footer>
  <script src="/assets/site.js" defer></script>
</body>
</html>
`;
}

function copyDir(src, dst) {
  if (!fs.existsSync(src)) return;
  fs.mkdirSync(dst, { recursive: true });
  for (const entry of fs.readdirSync(src, { withFileTypes: true })) {
    const from = path.join(src, entry.name);
    const to = path.join(dst, entry.name);
    if (entry.isDirectory()) copyDir(from, to);
    else fs.copyFileSync(from, to);
  }
}

function build() {
  fs.rmSync(distDir, { recursive: true, force: true });
  fs.mkdirSync(path.join(distDir, 'assets'), { recursive: true });
  fs.mkdirSync(path.join(distDir, 'fonts'), { recursive: true });

  copyDir(publicDir, distDir);

  // Copy static assets
  fs.copyFileSync(path.join(siteRoot, 'src', 'styles.css'), path.join(distDir, 'assets', 'styles.css'));
  fs.copyFileSync(path.join(siteRoot, 'src', 'site.js'), path.join(distDir, 'assets', 'site.js'));

  // Copy SIL OFL IBM Plex fonts from repository assets/fonts/
  for (const file of fs.readdirSync(fontsSrc)) {
    if (file.startsWith('IBMPlex') || file === 'OFL-IBM-Plex.txt') {
      fs.copyFileSync(path.join(fontsSrc, file), path.join(distDir, 'fonts', file));
    }
  }

  const routes = [];
  for (const file of fs.readdirSync(srcPages)) {
    if (!file.endsWith('.html')) continue;
    const raw = fs.readFileSync(path.join(srcPages, file), 'utf8');
    const { meta, body } = parseFrontmatter(raw);
    const slug = file === 'index.html' ? '' : file.slice(0, -'.html'.length);
    const routePath = slug ? `/${slug}` : '/';
    const html = renderLayout({
      title: meta.title || 'AteX Music',
      description: meta.description || 'AteX Music for Windows PC.',
      routePath,
      body,
    });

    if (file === '404.html') {
      fs.writeFileSync(path.join(distDir, '404.html'), html, 'utf8');
      continue;
    }

    const outPath = slug ? path.join(distDir, slug, 'index.html') : path.join(distDir, 'index.html');
    fs.mkdirSync(path.dirname(outPath), { recursive: true });
    fs.writeFileSync(outPath, html, 'utf8');
    routes.push(routePath);
  }

  // Also emit flat sitemap.xml
  const sitemap = `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
${routes
  .sort()
  .map((r) => `  <url><loc>${BASE_URL}${r === '/' ? '/' : r}</loc></url>`)
  .join('\n')}
</urlset>
`;
  fs.writeFileSync(path.join(distDir, 'sitemap.xml'), sitemap, 'utf8');

  console.log(`Built ${routes.length} pages + 404.html to site/dist/`);
}

build();

if (process.argv.includes('--serve')) {
  const mime = {
    '.html': 'text/html; charset=utf-8',
    '.css': 'text/css; charset=utf-8',
    '.js': 'text/javascript; charset=utf-8',
    '.svg': 'image/svg+xml',
    '.png': 'image/png',
    '.ico': 'image/x-icon',
    '.ttf': 'font/ttf',
    '.txt': 'text/plain; charset=utf-8',
    '.xml': 'application/xml; charset=utf-8',
  };
  const port = 4321;
  http
    .createServer((req, res) => {
      const urlPath = (req.url || '/').split('?')[0];
      const safe = path.normalize(urlPath).replace(/^(\.\.[/\\])+/, '');
      let filePath = path.join(distDir, safe);
      if (fs.existsSync(filePath) && fs.statSync(filePath).isDirectory()) {
        filePath = path.join(filePath, 'index.html');
      } else if (!path.extname(filePath) && fs.existsSync(path.join(filePath, 'index.html'))) {
        filePath = path.join(filePath, 'index.html');
      }
      if (!fs.existsSync(filePath) || !filePath.startsWith(distDir)) {
        res.writeHead(404, { 'Content-Type': 'text/html; charset=utf-8' });
        res.end(fs.readFileSync(path.join(distDir, '404.html')));
        return;
      }
      const ext = path.extname(filePath);
      res.writeHead(200, { 'Content-Type': mime[ext] || 'application/octet-stream' });
      fs.createReadStream(filePath).pipe(res);
    })
    .listen(port, '127.0.0.1', () => {
      console.log(`Serving AteX Music site at http://127.0.0.1:${port}/`);
    });
}
