// Builds the Kalipso website into dist/ from the Markdown in docs/ and facts read from the Rust code.
//
//   node build.ts            build once
//   node build.ts --serve    serve dist/ on http://localhost:8000, rebuilding on every page load

import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { stripTypeScriptTypes } from 'node:module';
import { dirname, extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Marked } from 'marked';
import { type Facts, type Page, GITHUB, esc, home, ide, install, layout } from './src/html.ts';
import { type Icon, icon, sea } from './src/icons.ts';
import { changelog, compare, license, privacy, security } from './src/pages.ts';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = join(HERE, '..');
const DOCS = join(REPO, 'docs');
const OUT = join(HERE, 'dist');
/** The tutorials' videos, which record.ts makes. */
const VIDEOS = join(HERE, 'videos');
const read = (path: string) => readFileSync(join(REPO, path), 'utf8');

/** Docs in the order the Explorer lists them; other docs/*.md follow alphabetically. */
const DOC_ORDER = ['index', 'installation', 'desktop', 'cli', 'editor', 'files', 'git', 'agents', 'keys', 'language-servers', 'configuration', 'troubleshooting', 'faq', 'development'];
/** Each tutorial's icon on the tutorials page, by its URL's name. */
const TUTORIAL_ICONS: Record<string, Icon> = {
  'first-session': 'terminal',
  'git-flow': 'git',
  agents: 'users',
  'make-it-yours': 'palette',
  'ask-in-the-editor': 'chat',
  'find-and-read': 'search',
  'projects-in-tabs': 'layers',
  'tab-menus': 'columns',
};
/** Where the site is served from: GitHub Pages' /kalipso/ by default, / on kalipso.sh. Only 404.html needs it. */
const BASE = process.env.SITE_BASE ?? '/kalipso/';
/** Where pages say they live, for search engines and link previews: only kalipso.sh's build knows. */
const SITE = BASE === '/' ? 'https://kalipso.sh/' : '';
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
  const theme = read('src/ui/theme.rs');
  // A gradient theme's top and bottom colors. Its middle is its background.
  const gradients = new Map(
    [...(theme.match(/GRADIENTS: [^=]+= \[([^\]]+)\]/)?.[1] ?? '').matchAll(/\("([^"]+)", "(#\w{6})", "(#\w{6})"\)/g)].map(
      ([, name, top, bottom]) => [name, [top, bottom]],
    ),
  );
  const themes = [...theme.matchAll(/\("([^"]+)", "(#\w{6})", "(#\w{6})", "(#\w{6})"\)/g)].map(([, name, bg, fg, cursor]) => {
    const g = gradients.get(name);
    return { name, bg, fg, cursor, accent: contrast(cursor, bg) >= 4.5 ? cursor : fg, ...(g && { grad: [g[0], bg, g[1]] }) };
  });
  const palette = theme.match(/PALETTE: \[&str; 16\] = \[([^\]]+)\]/)?.[1].match(/#\w{6}/g) ?? [];
  // ratatui's Color names, in ANSI order.
  const ansi = 'Black Red Green Yellow Blue Magenta Cyan Gray DarkGray LightRed LightGreen LightYellow LightBlue LightMagenta LightCyan White'.split(' ');
  const accents = [...theme.matchAll(/\("(\w+)", Color::(\w+)\)/g)].map(([, name, color]) => ({
    name,
    color: palette[ansi.indexOf(color)],
  }));
  const claude = read('src/agents/claude.rs');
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
  // The footer, as kalipso-cli draws it: its buttons, and what their popovers list.
  const commandsRs = read('src/ui/commands.rs');
  const list = commandsRs.slice(commandsRs.indexOf('pub const COMMANDS'), commandsRs.indexOf('\n];', commandsRs.indexOf('pub const COMMANDS')));
  const commands = [
    ...[...list.matchAll(/keys\(\s*"([^"]+)",\s*"([^"]*)",\s*(\w+(?:\([\w:]+\))?)/g)].map(([, name, keys, place]) => ({ name, keys, place })),
    // The Kalipso window's own commands, such as a new project tab.
    ...[...list.matchAll(/window\(\s*"([^"]+)",\s*"([^"]*)"/g)].map(([, name, keys]) => ({ name, keys, place: 'Here' })),
  ];
  const kinds = new Map([...list.matchAll(/popover\(\s*"([^"]+)",\s*Popover::(\w+)/g)].map(([, name, kind]) => [name, kind.toLowerCase()]));
  const footer = [...(commandsRs.match(/pub const FOOTER[^=]*= \[([\s\S]*?)\];/)?.[1] ?? '').matchAll(/\("([^"]+)", "([^"]+)"\)/g)].map(
    ([, label, name]) => ({ label, pop: kinds.get(name) ?? '', name }),
  );
  const app = read('src/app.rs');
  const text = Object.fromEntries([...app.matchAll(/^const (\w+): &str = "([^"]*)";/gm)].map(([, k, v]) => [k, v]));
  const layouts = [...app.matchAll(/\("(Layout: [^"]+)", ([\d.]+), ([\d.]+)\)/g)].map(([, name, files, term]) => ({ name, files: +files, term: +term }));
  const strings = (name: string) => claude.match(new RegExp(`pub const ${name}: \\[&str; \\d+\\] = \\[([^\\]]+)\\]`))?.[1].match(/"[^"]+"/g)?.map((s) => s.slice(1, -1)) ?? [];
  const [, model = '', effort = ''] = claude.match(/pub const DEFAULT: \(&str, &str\) = \("([^"]+)", "([^"]+)"\)/) ?? [];
  const statsTabs = read('src/footer/stats.rs').match(/pub const TABS: \[&str; \d+\] = \[([^\]]+)\]/)?.[1].match(/"[^"]+"/g)?.map((s) => s.slice(1, -1)) ?? [];
  const specs = read('src/agents/skills.rs');
  const skills = specs
    .slice(specs.indexOf('pub static SPECS'), specs.indexOf('\n];', specs.indexOf('pub static SPECS')))
    .split('spec(')
    .slice(1)
    .map((spec) => ({ label: spec.match(/"[^"]*",\s*"([^"]+)"/)?.[1] ?? '', call: spec.match(/"([^"]*\{\}[^"]*)"/)?.[1].trim() ?? '' }));
  const problems = [
    !version && 'no version in Cargo.toml',
    footer.length < 5 && 'no FOOTER in src/ui/commands.rs',
    commands.length < 20 && `${commands.length} COMMANDS in src/ui/commands.rs, expected 20 or more`,
    !layouts.length && 'no LAYOUTS in src/app.rs',
    ['AI_COMPLETE', 'SHOW_FILES', 'SHOW_TERMINAL', 'SHOW_HIDDEN', 'SHOW_QUOTES', 'AUTO_UPDATE', 'ZOOM', 'SHELL', 'NEW_PROJECT', 'CLONE', 'RUN_TASK', 'REVEAL_ROOT', 'COPY_ROOT'].filter((k) => !text[k]).map((k) => `no ${k} in src/app.rs`).join(', '),
    (!model || !strings('MODELS').includes(model) || !strings('EFFORTS').includes(effort)) && 'unreadable MODELS, EFFORTS or DEFAULT in src/agents/claude.rs',
    (skills.length < 5 || skills.some((s) => !s.label)) && 'unreadable SPECS in src/agents/skills.rs',
    themes.length < 10 && `${themes.length} themes in src/ui/theme.rs, expected 10 or more`,
    (!gradients.size || [...gradients.keys()].some((name) => !themes.some((t) => t.name === name))) && 'unreadable GRADIENTS in src/ui/theme.rs',
    palette.length !== 16 && 'no 16-color PALETTE in src/ui/theme.rs',
    (accents.length < 2 || accents.some((a) => !a.color)) && 'unreadable ACCENTS in src/ui/theme.rs',
    agents.length < 11 && `${agents.length} agents in src/agents/claude.rs, expected 11 or more`,
    !claudeInstall && 'no Claude Code INSTALL in src/agents/claude.rs',
    statsTabs[0] !== 'Repo' && 'no TABS starting with Repo in src/footer/stats.rs',
  ].filter(Boolean);
  if (problems.length) throw new Error(`build.ts can't read the code it describes: ${problems.join('; ')}`);
  return {
    version,
    themes,
    accents,
    palette,
    agents: all,
    footer,
    commands,
    text,
    layouts,
    models: strings('MODELS'),
    efforts: strings('EFFORTS'),
    model,
    effort,
    skills,
    stats: stats(),
    statsTabs,
  };
}

/** The Stats popover's rows for this repository, as src/footer/stats.rs counts them: label, value, link. */
function stats(): [string, string, string][] {
  const git = (...args: string[]) => {
    try {
      return execFileSync('git', args, { cwd: REPO, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
    } catch {
      return '';
    }
  };
  // What git tracks, leaving out dotfiles, lock files, binary files and big ones.
  const files = git('ls-files', '-z').split('\0').filter((p) => p && !p.split('/').some((part) => part.startsWith('.')) && !/\.lock$|-lock\./.test(p));
  const kinds = new Map<string, number>();
  let [lines, todos] = [0, 0];
  for (const path of files) {
    let body: string;
    try {
      body = readFileSync(join(REPO, path), 'utf8');
    } catch {
      continue; // Deleted but not yet committed.
    }
    if (body.length > 2 * 1024 * 1024 || body.includes('\0')) continue;
    const n = body.split('\n').length - (body.endsWith('\n') ? 1 : 0);
    const kind = extname(path).slice(1) || path.split('/').pop()!;
    kinds.set(kind, (kinds.get(kind) ?? 0) + n);
    lines += n;
    todos += body.match(/\b(TODO|FIXME)\b/g)?.length ?? 0;
  }
  const shares = [...kinds].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).slice(0, 4);
  // The newest tag, even on another branch, as releases often are.
  const tag = git('for-each-ref', '--sort=-v:refname', '--sort=-creatordate', '--count=1', '--format=%(refname:short)', 'refs/tags');
  const head = git('log', '-1', '--format=%H%x00%h %s (%cs)').split('\0');
  const num = (n: number | string) => Number(n).toLocaleString('en-US');
  return [
    ['Files', num(files.length), GITHUB],
    ['Lines', num(lines), GITHUB],
    ['Languages', shares.map(([k, n]) => `${k} ${Math.floor((n * 100) / Math.max(lines, 1))}%`).join(' · '), GITHUB],
    ['TODO/FIXME', num(todos), `${GITHUB}/search?q=TODO+OR+FIXME&type=code`],
    ['Commits', num(git('rev-list', '--count', 'HEAD') || 0), `${GITHUB}/commits/main`],
    ['Latest tag', tag, `${GITHUB}/releases/tag/${tag}`],
    ['Contributors', num(git('shortlog', '-sn', 'HEAD').split('\n').filter(Boolean).length), `${GITHUB}/graphs/contributors`],
    ['Started', git('log', '--max-parents=0', '--format=%cs', 'HEAD').split('\n').pop() ?? '', `${GITHUB}/commits/main`],
    ['Last commit', head[1] ?? '', `${GITHUB}/commit/${head[0]}`],
    ['Remote', GITHUB.replace('https://', ''), GITHUB],
  ].filter(([, value]) => value && value !== '0') as [string, string, string][];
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
    p.html
      .replace(/<figure class="video">[\s\S]*?<\/figure>|<button class="at"[^>]*>[^<]*<\/button>/g, '')
      .split(/(?=<h[1-3] id=")/)
      .map((chunk) => {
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
  for (const t of tutorials) addVideo(t);
  [index.html, index.outline] = tutorialsIndex(tutorials);
  return all;
}

// ---- Videos ----

/** What record.ts wrote next to each video: its length, and when each heading's part starts. */
type Video = { duration: number; chapters: Record<string, number> };
const videoOf = (name: string): Video | undefined => {
  const file = join(VIDEOS, `${name}.json`);
  return existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : undefined;
};
const mmss = (s: number) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
const heading = (id: string, text: string) => `<h2 id="${id}"><a class="hash" href="#${id}" aria-hidden="true">##</a> ${text}</h2>\n`;

/** The real Kalipso window at work, with a button for each chapter. */
function player(name: string, root: string, v: Video, title: string, heads = new Map<string, string>()) {
  const chapters = Object.entries(v.chapters)
    .map(([id, t]) => `<li><button data-t="${t}"><time>${mmss(t)}</time>${esc(heads.get(id) ?? id)}</button></li>`)
    .join('');
  return `<figure class="video">
<video src="${root}videos/${name}.mp4" poster="${root}videos/${name}.webp" width="1600" height="900" controls playsinline preload="none" aria-label="${esc(title)}, a ${mmss(v.duration)} video of the Kalipso window"></video>
<figcaption><span>${icon('terminal')}${mmss(v.duration)} of the real Kalipso window, every key captioned under it</span><button data-cmd="wide" title="Zoom the editor pane">Alt+Z wider</button></figcaption>
${chapters && `<ol class="chapters" aria-label="Chapters">${chapters}</ol>`}
</figure>\n`;
}

/** A tutorial's video goes after its introduction, and each heading that is a chapter gets a ▶ to it. */
function addVideo(page: Page) {
  const name = page.url.split('/')[1];
  const v = videoOf(name);
  if (!v) return;
  const heads = new Map(page.outline.map((h) => [h.id, h.head]));
  for (const id of Object.keys(v.chapters)) if (!heads.has(id)) missing.push(`site/videos/${name}.json → #${id}`);
  const at = page.html.indexOf('<h2 ');
  page.html =
    page.html.slice(0, at) +
    player(name, '../../', v, page.title, heads) +
    page.html.slice(at).replace(/<h2 id="([^"]+)">([\s\S]*?)<\/h2>/g, (all, id: string, inner: string) => {
      const t = v.chapters[id];
      return t === undefined ? all : `<h2 id="${id}">${inner}<button class="at" data-t="${t}" aria-label="Play this part, from ${mmss(t)}">▶ ${mmss(t)}</button></h2>`;
    });
}

/** The tutorials page: the tour, then a card for each tutorial with its video's first frame. */
function tutorialsIndex(tutorials: Page[]): [string, Page['outline']] {
  const tour = videoOf('tour');
  const total = tutorials.reduce((sum, t) => sum + (videoOf(t.url.split('/')[1])?.duration ?? 0), 0);
  const cards = tutorials.map((t, i) => {
    const name = t.url.split('/')[1];
    const v = videoOf(name);
    // The first few shortcuts it teaches, from its steps: Alt+→ rather than Alt, +, →, and not plain keys like Enter.
    const caps = [...t.html.matchAll(/<span class="caps">((?:(?!<\/span>)[\s\S])*)<\/span>/g)].flatMap((m) => m[1].split('<i>then</i>'));
    const keys = [...new Set(caps.map((c) => decode(c.replace(/<i>\+<\/i>/g, '+'))).filter((c) => /\+|^F\d/.test(c)))].slice(0, 5);
    const thumb = v
      ? `<span class="thumb"><img src="../videos/${name}.webp" alt="" width="1600" height="900" loading="lazy"><span class="dur">▶ ${mmss(v.duration)}</span></span>`
      : '';
    return `<li><a href="../${t.url}">${thumb}<span class="txt"><b>${String(i + 1).padStart(2, '0')}</b><strong>${icon(TUTORIAL_ICONS[name] ?? 'book')}${esc(t.title)}</strong><span>${esc(t.summary)}</span>${keys.length ? `<span class="learn">${keys.map((k) => `<kbd>${esc(k)}</kbd>`).join('')}</span>` : ''}</span></a></li>`;
  });
  const html = `<h1 id="tutorials">Tutorials</h1>
<p>Short, hands-on walks through Kalipso${total ? `, ${Math.round(total / 60)} minutes of video in all` : ''}. Each video is the real window, with every key it presses captioned under it, and each of its chapters is a section of the text: watch one, then do it in a project of your own.</p>
${tour ? player('tour', '../', tour, 'Kalipso in a minute') : ''}${heading('start-here', 'Start here')}<ol class="tuts">${cards.join('')}</ol>`;
  const outline = [
    { level: 1, id: 'tutorials', head: 'Tutorials' },
    { level: 2, id: 'start-here', head: 'Start here' },
  ];
  return [html, outline];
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
    write(url, layout({ f, root: '../'.repeat(url.split('/').length - 1), canonical: SITE && SITE + url, ...o }));

  shell('', { title: 'Kalipso: the multi-agent IDE that lives in your terminal', desc: TAGLINE, tab: 'home', bodyClass: 'home', body: home(f, ''), scripts: ['home.js'] });
  shell('install/', { title: 'Install · Kalipso', desc: 'Install Kalipso and kalipso-cli on Linux, macOS and Windows.', tab: 'install', bodyClass: 'deck', body: install(f, '../') });
  const deck = (url: string, mode: string, desc: string, body: string, scripts?: string[]) =>
    shell(url, { title: `${mode} · Kalipso`, desc, tab: '', bodyClass: 'deck', body, scripts });
  deck('license/', 'License', 'Kalipso is open source under the MIT License, built on Ratatui, WezTerm and other open-source projects.', license(read('LICENSE')));
  deck('privacy/', 'Privacy', 'No telemetry, no analytics, no account: every request Kalipso and kalipso.sh make, and how to turn the optional ones off.', privacy('../'));
  deck('security/', 'Security', 'How to report a vulnerability in Kalipso privately, and what Kalipso does to keep a cloned repository from running code.', security('../'));
  deck('compare/', 'Compare', 'Kalipso next to Cursor, VS Code, Zed and tmux with agent CLIs: agents, editing, git, SSH, license and price.', compare('../'));
  deck('changelog/', 'Changelog', 'Every Kalipso release, newest first, with what changed.', changelog());
  for (const p of all) {
    const root = '../'.repeat(p.url.split('/').length - 1);
    shell(p.url, { title: `${p.title} · Kalipso ${p.group}`, desc: p.summary || TAGLINE, tab: p.group, bodyClass: 'docs', body: ide(f, root, p, all) });
  }
  // A 404 that GitHub Pages serves from any depth, so it links absolutely.
  writeFileSync(
    join(OUT, '404.html'),
    layout({ f, root: BASE, title: 'Not found · Kalipso', desc: TAGLINE, tab: 'home', bodyClass: 'deck', body: `<main id="main" class="lost"><h1 class="big">Lost at sea.</h1>${sea()}<p class="lede">bash: no such page. Search with <kbd>Ctrl</kbd><kbd>P</kbd>, or head back to dry land:</p><div class="ctas"><a class="btn primary" href="${BASE}">${icon('home')}Home</a><a class="btn" href="${BASE}docs/">${icon('book')}Docs</a><a class="btn" href="${BASE}tutorials/">${icon('terminal')}Tutorials</a><a class="btn" href="${BASE}install/">${icon('download')}Install</a></div></main>` }),
  );

  writeFileSync(join(OUT, 'search.json'), JSON.stringify(searchIndex(all)));
  writeFileSync(join(OUT, 'agents.json'), JSON.stringify(f.agents));
  for (const f of ['logo.svg', 'ratatui.svg', 'wezterm.svg']) cpSync(join(DOCS, f), join(OUT, f));
  if (existsSync(VIDEOS)) cpSync(VIDEOS, join(OUT, 'videos'), { recursive: true, filter: (f) => !f.endsWith('.json') });
  cpSync(join(DOCS, 'screenshot.png'), join(OUT, 'og.png'));
  for (const f of ['style.css', 'nexow.png']) cpSync(join(HERE, 'src', f), join(OUT, f));
  for (const name of ['main', 'home'])
    writeFileSync(join(OUT, `${name}.js`), stripTypeScriptTypes(readFileSync(join(HERE, 'src', `${name}.ts`), 'utf8')));
  writeFileSync(join(OUT, '.nojekyll'), '');
  if (SITE) {
    writeFileSync(join(OUT, 'sitemap.xml'), `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${[...written.keys()].map((url) => `  <url><loc>${SITE}${url}</loc></url>`).join('\n')}\n</urlset>\n`);
    writeFileSync(join(OUT, 'robots.txt'), `User-agent: *\nAllow: /\nSitemap: ${SITE}sitemap.xml\n`);
  }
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

const TYPES: Record<string, string> = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.svg': 'image/svg+xml', '.png': 'image/png', '.webp': 'image/webp', '.mp4': 'video/mp4', '.xml': 'application/xml', '.txt': 'text/plain' };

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
    const data = readFileSync(file);
    const type = TYPES[extname(file)] ?? 'application/octet-stream';
    // Byte ranges, which Safari needs to play a video, and every browser to seek in one.
    const range = /^bytes=(\d*)-(\d*)$/.exec(req.headers.range ?? '');
    if (!range) return res.writeHead(200, { 'content-type': type, 'accept-ranges': 'bytes' }).end(data);
    const start = range[1] ? +range[1] : Math.max(0, data.length - +range[2]);
    const end = range[1] && range[2] ? Math.min(+range[2], data.length - 1) : data.length - 1;
    res.writeHead(206, { 'content-type': type, 'content-range': `bytes ${start}-${end}/${data.length}` }).end(data.subarray(start, end + 1));
  }).listen(8000, () => console.log('http://localhost:8000 (rebuilds on every page load)'));
} else {
  console.log(`built ${build()} pages into ${OUT}`);
}
