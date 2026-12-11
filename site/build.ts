// Builds the Kalipso website into dist/ from the Markdown in docs/ and facts read from the Rust code.
//
//   node build.ts            build once
//   node build.ts --serve    serve dist/ on http://localhost:8000, rebuilding on every page load

import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { stripTypeScriptTypes } from 'node:module';
import { dirname, extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Marked } from 'marked';
import { type Facts, type Page, GITHUB, esc, home, ide, install, layout } from './src/html.ts';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = join(HERE, '..');
const DOCS = join(REPO, 'docs');
const OUT = join(HERE, 'dist');
const read = (path: string) => readFileSync(join(REPO, path), 'utf8');

/** Docs in the order the Files pane lists them; other docs/*.md follow alphabetically. */
const DOC_ORDER = ['index', 'installation', 'desktop', 'cli', 'language-servers', 'troubleshooting', 'development'];
/** Where the site is served from: GitHub Pages' /kalipso/ by default, / on kalipso.sh. Only 404.html needs it. */
const BASE = process.env.SITE_BASE ?? '/kalipso/';
const TAGLINE =
  'Multi-agent open-source IDE for the terminal: Claude Code, Codex, Antigravity CLI, OpenCode, Copilot CLI and seven more coding agents side by side, each session with its own model and skills.';

/** WCAG contrast ratio of two #rrggbb colors. */
function contrast(a: string, b: string) {
  const lum = (hex: string) =>
    [1, 3, 5]
      .map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
      .map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4))
      .reduce((sum, c, i) => sum + c * [0.2126, 0.7152, 0.0722][i], 0);
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

/** Version, themes and agents, from the code itself so the site can't drift from it. */
function facts(): Facts {
  const version = read('Cargo.toml').match(/^version = "(.+)"/m)?.[1] ?? '';
  const theme = read('src/theme.rs');
  const themes = [...theme.matchAll(/\("([^"]+)", "(#\w{6})", "(#\w{6})", "(#\w{6})"\)/g)].map(
    ([, name, bg, fg, cursor]) => ({ name, bg, fg, cursor, accent: contrast(cursor, bg) >= 4.5 ? cursor : fg }),
  );
  const palette = theme.match(/PALETTE: \[&str; 16\] = \[([^\]]+)\]/)?.[1].match(/#\w{6}/g) ?? [];
  // ratatui's Color names, in ANSI order.
  const ansi = 'Black Red Green Yellow Blue Magenta Cyan Gray DarkGray LightRed LightGreen LightYellow LightBlue LightMagenta LightCyan White'.split(' ');
  const accents = [...theme.matchAll(/\("(\w+)", Color::(\w+)\)/g)].map(([, name, color]) => ({
    name,
    color: palette[ansi.indexOf(color)],
  }));
  const claude = read('src/claude.rs');
  const start = claude.indexOf('pub static AGENTS');
  const table = claude.slice(start, claude.indexOf('\n];', start));
  const agents = [...table.matchAll(/(?:agent_row\(\s*|label: )"([^"]+)",\s*(?:program: )?"([^"]+)",\s*(?:install: )?"([^"]+)"/g)].map(
    ([, label, program, install]) => ({ label, program, install }),
  );
  const claudeInstall = claude.match(/const INSTALL: &str = "([^"]+)"/)?.[1] ?? '';
  const all = [
    { label: 'Terminal', program: '$SHELL', install: '' },
    { label: 'Claude Code', program: 'claude', install: claudeInstall },
    ...agents,
  ].map((a, i) => ({ ...a, key: '123456789abcdefgh'[i] }));
  const problems = [
    !version && 'no version in Cargo.toml',
    themes.length !== 10 && `${themes.length} themes in src/theme.rs, expected 10`,
    palette.length !== 16 && 'no 16-color PALETTE in src/theme.rs',
    (accents.length < 2 || accents.some((a) => !a.color)) && 'unreadable ACCENTS in src/theme.rs',
    agents.length < 11 && `${agents.length} agents in src/claude.rs, expected 11 or more`,
    !claudeInstall && 'no Claude Code INSTALL in src/claude.rs',
  ].filter(Boolean);
  if (problems.length) throw new Error(`build.ts can't read the code it describes: ${problems.join('; ')}`);
  return { version, themes, accents, palette, agents: all };
}

// ---- Markdown ----

const decode = (html: string) =>
  html
    .replace(/<[^>]+>/g, '')
    .replace(/&(amp|lt|gt|quot|#39);/g, (_, e: string) => ({ amp: '&', lt: '<', gt: '>', quot: '"', '#39': "'" })[e]!);
/** GitHub's heading anchors, so links like installation.md#updates keep working. */
const slug = (s: string) => s.toLowerCase().trim().replace(/[^\w\- ]/g, '').replace(/ /g, '-');

/** What the renderer needs to know about the page it's on. */
let ctx = { src: '', root: '', seen: new Map<string, number>() };
const byMd = new Map<string, Page>();
/** Links in the Markdown to files that don't exist. */
const missing: string[] = [];

/** A link in docs/<ctx.src>, as a link on the site (or to the file on GitHub). */
function resolve(href: string) {
  if (/^[a-z]+:|^#/i.test(href)) return href;
  const url = new URL(href, `file:///docs/${ctx.src}`);
  const page = byMd.get(url.pathname.replace(/^\/docs\//, ''));
  if (page) return ctx.root + page.url + url.hash;
  if (!existsSync(join(REPO, decodeURIComponent(url.pathname)))) missing.push(`docs/${ctx.src} → ${href}`);
  return `${GITHUB}/blob/main${url.pathname}${url.hash}`;
}

const COMMENT: Record<string, string> = { sh: '#', bash: '#', powershell: '#', tmux: '#', lua: '--', toml: '#' };

/** Just enough color for shell snippets: commands, flags, strings, comments. */
function highlight(code: string, lang: string) {
  const comment = COMMENT[lang];
  if (!comment) return esc(code);
  const token = new RegExp(`(${comment}.*$)|('[^']*'|"[^"]*")|(-{1,2}[\\w-]+)|(\\S+)|(\\s+)`, 'g');
  return code
    .split('\n')
    .map((line) => {
      let first = true;
      return [...line.matchAll(token)]
        .map(([all, c, s, flag, word]) => {
          const cls = c ? 'c' : s ? 's' : flag ? 'f' : word && first ? 'k' : '';
          if (word || s || flag) first = false;
          return cls ? `<b class="${cls}">${esc(all)}</b>` : esc(all);
        })
        .join('');
    })
    .join('\n');
}

const marked: Marked = new Marked({
  gfm: true,
  renderer: {
    heading({ tokens, depth }) {
      const html = this.parser.parseInline(tokens);
      let id = slug(decode(html));
      const n = ctx.seen.get(id) ?? 0;
      ctx.seen.set(id, n + 1);
      if (n) id += `-${n}`;
      const hash = depth > 1 ? `<a class="hash" href="#${id}" aria-hidden="true">${'#'.repeat(depth)}</a> ` : '';
      return `<h${depth} id="${id}">${hash}${html}</h${depth}>\n`;
    },
    link({ href, tokens }) {
      const label = this.parser.parseInline(tokens);
      return `<a href="${esc(resolve(href))}">${label}</a>`;
    },
    code({ text, lang }) {
      if (lang === 'keys') return keys(text);
      return `<div class="code" data-lang="${esc(lang ?? '')}"><pre><code>${highlight(text, lang ?? '')}</code></pre></div>\n`;
    },
  },
});

/**
 * A ```keys block, one step per line: keys, two spaces, what they do. "a, b" is a then b;
 * a quoted "text" is something to type.
 *
 *   Alt+3       Focus the Claude pane
 *   "fix it"    Ask Claude
 */
function keys(src: string): string {
  const rows = src
    .trim()
    .split('\n')
    .map((line) => {
      const [combo, ...rest] = line.trim().split(/\s{2,}/);
      const caps = combo.startsWith('"')
        ? `<q>${esc(combo.slice(1, -1))}</q>`
        : combo
            .split(', ')
            .map((c) => c.split(/(?<=.)\+(?=.)/).map((k) => `<kbd>${esc(k)}</kbd>`).join('<i>+</i>'))
            .join('<i>then</i>');
      return `<li><span class="caps">${caps}</span><span>${marked.parseInline(rest.join(' '))}</span></li>`;
    });
  return `<ol class="keys">${rows.join('')}</ol>\n`;
}

/** Renders a page's Markdown, and fills its outline. */
function render(page: Page, source: string) {
  ctx = { src: page.src, root: '../'.repeat(page.url.split('/').length - 1), seen: new Map() };
  page.html = (marked.parse(source) as string)
    .replace(/<table>/g, '<div class="table"><table>')
    .replace(/<\/table>/g, '</table></div>');
  page.outline = [...page.html.matchAll(/<h([1-3]) id="([^"]+)">([\s\S]*?)<\/h\1>/g)].map(([, level, id, head]) => ({
    level: +level,
    id,
    head: decode(head).replace(/^#+ /, ''),
  }));
}

/** Sections of every page, for the search box and the docs shell's grep. */
function searchIndex(pages: Page[]) {
  return pages.flatMap((p) =>
    p.html.split(/(?=<h[1-3] id=")/).map((chunk) => {
      const [, id = '', head = ''] = chunk.match(/^<h[1-3] id="([^"]+)">([\s\S]*?)<\/h[1-3]>/) ?? [];
      return {
        p: p.title,
        h: decode(head).replace(/^#+ /, '') || p.title,
        u: p.url + (id && head !== p.title ? `#${id}` : ''),
        // Cells and items end with a space, so their words don't run together.
        x: decode(chunk.replace(/^<h[1-3][\s\S]*?<\/h[1-3]>/, '').replace(/<\/(td|th|li|p|tr)>/g, ' ')).replace(/\s+/g, ' ').trim(),
      };
    }),
  );
}

// ---- Pages ----

function pages(): Page[] {
  missing.length = 0;
  byMd.clear();
  const titled = (src: string, md: string) => md.match(/^# (.+)$/m)?.[1] ?? src;
  /** The first paragraph, as plain text. */
  const summary = (md: string, src: string) => {
    ctx = { src, root: '', seen: new Map() };
    const first = md.split(/\n\s*\n/).find((b) => b.trim() && !/^[#|`>-]/.test(b.trim())) ?? '';
    return decode(marked.parseInline(first) as string).replace(/\s+/g, ' ').trim();
  };
  const mds = readdirSync(DOCS)
    .filter((f) => f.endsWith('.md'))
    .map((f) => f.slice(0, -3))
    .sort((a, b) => (DOC_ORDER.indexOf(a) + 1 || 99) - (DOC_ORDER.indexOf(b) + 1 || 99) || a.localeCompare(b));
  const docs: Page[] = mds.map((name) => {
    const md = readFileSync(join(DOCS, `${name}.md`), 'utf8');
    return { url: name === 'index' ? 'docs/' : `docs/${name}/`, title: name === 'index' ? 'Overview' : titled(name, md), file: `${name}.md`, src: `${name}.md`, group: 'docs', summary: summary(md, `${name}.md`), html: md, outline: [] };
  });
  const tdir = join(DOCS, 'tutorials');
  const tutorials: Page[] = (existsSync(tdir) ? readdirSync(tdir) : [])
    .filter((f) => f.endsWith('.md'))
    .sort()
    .map((f) => {
      const md = readFileSync(join(tdir, f), 'utf8');
      return { url: `tutorials/${f.slice(0, -3).replace(/^\d+-/, '')}/`, title: titled(f, md), file: f, src: `tutorials/${f}`, group: 'tutorials', summary: summary(md, `tutorials/${f}`), html: md, outline: [] };
    });
  const index: Page = { url: 'tutorials/', title: 'Tutorials', file: 'index.md', src: '', group: 'tutorials', summary: '', html: '', outline: [] };
  const all = [...docs, index, ...tutorials];
  for (const p of all) if (p.src) byMd.set(p.src, p);
  for (const p of all) if (p.src) render(p, p.html);
  index.html = `<h1 id="tutorials">Tutorials</h1>
<p>Short, hands-on walks through kalipso-cli. Each one is a list of real keys to press, so keep a project open beside it.</p>
<ol class="cards">${tutorials.map((t, i) => `<li><a href="../${t.url}"><b>${String(i + 1).padStart(2, '0')}</b><span><strong>${esc(t.title)}</strong>${esc(t.summary)}</span></a></li>`).join('')}</ol>`;
  index.outline = [{ level: 1, id: 'tutorials', head: 'Tutorials' }];
  return all;
}

// ---- Build ----

function build() {
  const f = facts();
  const all = pages();
  rmSync(OUT, { recursive: true, force: true });
  const written = new Map<string, string>();
  const write = (url: string, html: string) => {
    mkdirSync(join(OUT, url), { recursive: true });
    writeFileSync(join(OUT, url, 'index.html'), html);
    written.set(url, html);
  };
  const shell = (url: string, o: Omit<Parameters<typeof layout>[0], 'f' | 'root'>) =>
    write(url, layout({ f, root: '../'.repeat(url.split('/').length - 1), ...o }));

  shell('', { title: 'Kalipso: the multi-agent IDE that lives in your terminal', desc: TAGLINE, tab: 'home', mode: 'Home', bodyClass: 'home', body: home(f, ''), scripts: ['home.js'] });
  shell('install/', { title: 'Install · Kalipso', desc: 'Install Kalipso and kalipso-cli on Linux, macOS and Windows.', tab: 'install', mode: 'Install', bodyClass: 'deck', body: install(f, '../') });
  for (const p of all) {
    const root = '../'.repeat(p.url.split('/').length - 1);
    shell(p.url, { title: `${p.title} · Kalipso ${p.group}`, desc: p.summary || TAGLINE, tab: p.group, mode: 'Editor', bodyClass: 'docs', body: ide(f, root, p, all) });
  }
  // A 404 that GitHub Pages serves from any depth, so it links absolutely.
  writeFileSync(
    join(OUT, '404.html'),
    layout({ f, root: BASE, title: 'Not found · Kalipso', desc: TAGLINE, tab: 'home', mode: '404', bodyClass: 'deck', body: `<main id="main" class="lost"><pre aria-hidden="true">  ~  ~   ~ ~    ~\n ~   ~ ~    ~  ~</pre><h1 class="big">Lost at sea.</h1><p class="lede">bash: no such page. Try <a href="${BASE}docs/">the docs</a>, or press <kbd>Ctrl</kbd><kbd>P</kbd>.</p></main>` }),
  );

  writeFileSync(join(OUT, 'search.json'), JSON.stringify(searchIndex(all)));
  writeFileSync(join(OUT, 'agents.json'), JSON.stringify(f.agents));
  for (const f of ['logo.svg', 'ratatui.svg', 'wezterm.svg']) cpSync(join(DOCS, f), join(OUT, f));
  cpSync(join(HERE, 'src', 'style.css'), join(OUT, 'style.css'));
  for (const name of ['main', 'home'])
    writeFileSync(join(OUT, `${name}.js`), stripTypeScriptTypes(readFileSync(join(HERE, 'src', `${name}.ts`), 'utf8')));
  writeFileSync(join(OUT, '.nojekyll'), '');
  checkLinks(written);
  return written.size + 1;
}

/** Every link between pages must land on a file, and on a heading when it names one. */
function checkLinks(written: Map<string, string>) {
  const broken = missing.splice(0);
  for (const [url, html] of written)
    for (const [, href] of html.matchAll(/(?:href|src)="([^"]+)"/g)) {
      if (/^(?:[a-z]+:|\/)/i.test(href)) continue;
      const target = new URL(href.replace(/&amp;/g, '&'), `http://site/${url}`);
      const path = decodeURIComponent(target.pathname.slice(1));
      const page = path === '' || path.endsWith('/') ? written.get(path) : undefined;
      if (page === undefined && !existsSync(join(OUT, path))) broken.push(`${url || '/'} → ${href}`);
      else if (target.hash && page !== undefined && !page.includes(`id="${decodeURIComponent(target.hash.slice(1))}"`)) broken.push(`${url || '/'} → ${href}`);
    }
  if (broken.length) throw new Error(`broken links:\n  ${broken.join('\n  ')}`);
}

const TYPES: Record<string, string> = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.svg': 'image/svg+xml' };

if (process.argv.includes('--serve')) {
  build();
  createServer((req, res) => {
    let path = normalize(decodeURIComponent((req.url ?? '/').split('?')[0])).replace(/^(\.\.[/\\])+/, '').replace(/^\/kalipso\//, '/');
    if (path.endsWith('/')) path += 'index.html';
    if (path.endsWith('.html')) {
      try {
        build();
      } catch (e) {
        res.writeHead(500, { 'content-type': 'text/plain' }).end(String(e));
        return;
      }
    }
    const file = join(OUT, path);
    if (file.startsWith(OUT) && existsSync(join(file, 'index.html'))) {
      res.writeHead(301, { location: `${path}/` }).end();
      return;
    }
    if (!file.startsWith(OUT) || !existsSync(file)) {
      res.writeHead(404, { 'content-type': 'text/html' }).end(readFileSync(join(OUT, '404.html')));
      return;
    }
    res.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream' }).end(readFileSync(file));
  }).listen(8000, () => console.log('http://localhost:8000 (rebuilds on every page load)'));
} else {
  console.log(`built ${build()} pages into ${OUT}`);
}
