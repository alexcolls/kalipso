// The site's page templates. build.ts fills them; main.ts and home.ts bring them to life.

import { type Icon, icon, sea } from './icons.ts';

/** accent is the cursor, or the foreground when the cursor is too dark to read on bg. */
/** `grad`: a gradient theme's colors from the top, its background in the middle. */
export type Theme = { name: string; bg: string; fg: string; cursor: string; accent: string; grad?: string[] };
export type Agent = { key: string; label: string; program: string; install: string };
export type Facts = {
  version: string;
  themes: Theme[];
  accents: { name: string; color: string }[];
  palette: string[];
  agents: Agent[];
  /** kalipso-cli's footer buttons: a popover's id, or '' for a command by its name. */
  footer: { label: string; pop: string; name: string }[];
  commands: { name: string; keys: string; place: string }[];
  /** src/app.rs's popover rows, like SHOW_FILES. */
  text: Record<string, string>;
  layouts: { name: string; files: number; term: number }[];
  models: string[];
  efforts: string[];
  model: string;
  effort: string;
  skills: { label: string; call: string }[];
  stats: [string, string, string][];
  /** The Stats popover's tabs: Repo's rows, then tabs of small charts. */
  statsTabs: string[];
};
export type Page = {
  url: string; // relative to the site root, like "docs/cli/"
  title: string;
  file: string; // its name in the Explorer
  src: string; // its Markdown under docs/, or "" when generated
  group: 'docs' | 'tutorials';
  summary: string;
  html: string;
  outline: { level: number; id: string; head: string }[];
};

export const GITHUB = 'https://github.com/nexow-ai/kalipso';
const RAW = 'https://raw.githubusercontent.com/nexow-ai/kalipso/main';
export const INSTALL = {
  unix: `curl -fsSL ${RAW}/install.sh | sh`,
  windows: `irm ${RAW}/install.ps1 | iex`,
  cli: `curl -fsSL ${RAW}/install-cli.sh | sh`,
};

export const esc = (s: string) =>
  s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]!);

type Tab = 'home' | 'docs' | 'tutorials' | 'install';

/** Every page: head, the tab bar on top, the footer below, and the popups they open. */
export function layout(o: {
  f: Facts;
  root: string;
  title: string;
  desc: string;
  tab: Tab | '';
  body: string;
  bodyClass: string;
  scripts?: string[];
  /** The page's absolute URL on kalipso.sh, or '' where the site isn't served from there. */
  canonical?: string;
}) {
  const { f, root } = o;
  const [first] = f.themes;
  const vars =
    `--bg:${first.bg};--fg:${first.fg};--accent:${first.accent};--cursor:${first.accent};` +
    f.palette.map((c, i) => `--c${i}:${c}`).join(';');
  const tabs: [Tab, string, string][] = [
    ['home', '', '~'],
    ['docs', 'docs/', 'docs'],
    ['tutorials', 'tutorials/', 'tutorials'],
    ['install', 'install/', 'install'],
  ];
  const scripts = ['main.js', ...(o.scripts ?? [])]
    .map((s) => `<script type="module" src="${root}${s}"></script>`)
    .join('');
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${esc(o.title)}</title>
<meta name="description" content="${esc(o.desc)}">
<meta name="theme-color" content="${first.bg}">
<meta property="og:type" content="website">
<meta property="og:site_name" content="Kalipso">
<meta property="og:title" content="${esc(o.title)}">
<meta property="og:description" content="${esc(o.desc)}">
<meta name="twitter:card" content="summary_large_image">
${o.canonical ? `<link rel="canonical" href="${o.canonical}">
<meta property="og:url" content="${o.canonical}">
<meta property="og:image" content="${new URL('/og.png', o.canonical)}">
` : ''}<link rel="icon" href="${root}logo.svg" type="image/svg+xml">
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Fira+Code:wght@400;500;700&family=Instrument+Serif:ital@0;1&display=swap">
<link rel="stylesheet" href="${root}style.css">
<style>:root{${vars}}</style>
<script>document.documentElement.classList.add('js');try{const v=JSON.parse(localStorage.getItem('kalipso.vars')||'{}');for(const k in v)document.documentElement.style.setProperty('--'+k,v[k])}catch{}</script>
${scripts}
</head>
<body class="${o.bodyClass}" data-root="${root}" data-version="${f.version}">
<a class="skip" href="#main">Skip to content</a>
<header class="bar">
  <a class="brand" href="${root}" aria-label="Kalipso home"><img src="${root}logo.svg" alt="" width="20" height="20"><b>&gt;_</b> kalipso</a>
  <nav class="tabs" aria-label="Site">
    ${tabs.map(([t, href, label], i) => `<a href="${root}${href}"${t === o.tab ? ' class="on" aria-current="page"' : ''}><i>${i + 1}:</i>${label}</a>`).join('')}
    <button class="newtab" data-cmd="palette" title="Every command (F1)" aria-label="Every command">+</button>
  </nav>
  <span class="grow"></span>
  <button class="search" data-cmd="find" aria-label="Search the docs"><span>search</span><kbd>Ctrl</kbd><kbd>P</kbd></button>
  <a class="gh" href="${GITHUB}">${icon('github')}github ↗</a>
</header>
${o.body}
${o.bodyClass === 'docs' ? '' : siteFooter(f, root)}
<footer class="foot">
  <span class="btns">${o.bodyClass === 'docs' ? '<button data-cmd="files" class="narrow">Explorer</button><button data-cmd="term" class="narrow">Terminal</button>' : ''}${f.footer.map(footerButton).join('')}</span>
  <span class="ticker" id="ticker" aria-live="off"></span>
  <button class="branch" data-pop="git" aria-haspopup="true">⎇ main</button>
  <button class="ver" data-pop="kalipso" aria-haspopup="true" title="Kalipso: version and updates"><span id="ver">v${f.version}</span> <i>▴</i></button>
</footer>
${popovers(f, root, o.bodyClass === 'docs')}
<div class="palette" id="palette" hidden>
  <div class="pbox" role="dialog" aria-modal="true" aria-label="Search">
    <b class="ptitle" id="pal-title">Search</b>
    <input id="pal-input" autocomplete="off" spellcheck="false" aria-controls="pal-list" placeholder="Search the docs">
    <ul id="pal-list" role="listbox"></ul>
    <div class="hint"><kbd>↑</kbd><kbd>↓</kbd> move <kbd>Enter</kbd> open <kbd>Esc</kbd> close</div>
  </div>
</div>
</body>
</html>
`;
}

/** The maker's mark: Nexow's wordmark, as a mask so it wears the theme's colors. */
const builtBy = () =>
  `<a class="nexow" href="https://nexow.studio" aria-label="Built by Nexow"><span aria-hidden="true">Built by</span><i aria-hidden="true"></i></a>`;

const LEGAL: [Icon, string, string][] = [
  ['scale', 'License', 'license/'],
  ['lock', 'Privacy', 'privacy/'],
  ['shield', 'Security', 'security/'],
  ['tag', 'Changelog', 'changelog/'],
];

/** The bottom of every page but the docs': where to go next, the fine print, and who made it. */
function siteFooter(f: Facts, root: string) {
  const cols: [string, [Icon, string, string][]][] = [
    ['Product', [['play', 'Tour', '#tour'], ['users', 'Agents', '#agents'], ['palette', 'Themes', '#themes'], ['download', 'Install', 'install/'], ['tag', 'Changelog', 'changelog/']]],
    ['Learn', [['book', 'Docs', 'docs/'], ['terminal', 'Tutorials', 'tutorials/'], ['question', 'FAQ', 'docs/faq/'], ['buoy', 'Troubleshooting', 'docs/troubleshooting/']]],
    ['Project', [['github', 'GitHub', GITHUB], ['download', 'Releases', `${GITHUB}/releases`], ['columns', 'Compare', 'compare/'], ['shield', 'Security', 'security/']]],
    ['Legal', [['scale', 'License', 'license/'], ['lock', 'Privacy', 'privacy/']]],
  ];
  const link = ([ic, label, href]: [Icon, string, string]) =>
    `<a href="${href.startsWith('http') ? href : root + href}">${icon(ic)}${label}</a>`;
  return `<footer class="site">
  <div class="cols">
    <div class="about">
      <a class="brand" href="${root}"><img src="${root}logo.svg" alt="" width="20" height="20"><b>&gt;_</b> kalipso</a>
      <p>The multi-agent IDE that lives in your terminal.</p>
      <p class="muted">v${f.version} · MIT · no telemetry</p>
    </div>
    ${cols.map(([head, links]) => `<nav aria-label="${head}"><b>${head}</b>${links.map(link).join('')}</nav>`).join('\n    ')}
  </div>
  <div class="legal">
    <span>© 2025–${new Date().getFullYear()} Alex Colls Outumuro · <a href="${root}license/">MIT License</a></span>
    ${builtBy()}
  </div>
</footer>`;
}

/** The site's keys, as Keys lists them: what, keys, the command a pick runs, and whether only the docs' panes take it. */
const KEYS: [string, string, string, boolean][] = [
  ['Next tab, on into the next pane', 'Alt+→', 'next', true],
  ['Previous tab, back into the previous pane', 'Alt+←', 'prev', true],
  ['Go to a tab of the focused pane, by number', 'Alt+1…9', '', true],
  ['Zoom the focused pane', 'Alt+Z', 'zoom', true],
  ['Hide or show the Explorer', 'Ctrl+B', 'files', true],
  ['Search the docs', 'Ctrl+P or /', 'find', false],
  ['Show every command', 'F1', 'palette', false],
  ['Previous or next page', 'Alt+PgUp/PgDn', '', true],
  ['Close a popup', 'Esc', '', false],
];

/** What the site does for kalipso-cli's footer buttons that run a command rather than open a popover. */
const FOOTER_CMDS: Record<string, string> = { 'Find a file by name': 'pages', "Search the project's text": 'find' };

function footerButton(b: Facts['footer'][number]) {
  if (b.pop) return `<button data-pop="${b.pop}" aria-haspopup="true">${esc(b.label)} <i>▴</i></button>`;
  const cmd = FOOTER_CMDS[b.name];
  if (!cmd) throw new Error(`The footer's "${b.label}" (${b.name}) has nothing to do on the site: add it to FOOTER_CMDS.`);
  return `<button data-cmd="${cmd}">${esc(b.label)}</button>`;
}

/**
 * kalipso-cli's footer popovers, with its rows: a ✓ on the current setting (or kalipso-cli's
 * default where the site has none), and what a pick does here: run the site's own command where
 * it has one, or else open the docs that explain the row.
 */
function popovers(f: Facts, root: string, docs: boolean) {
  /** A row: a command, or with `on` a setting, which a screen reader hears as checked or not, and with `radio` one of a set. */
  const row = (name: string, keys: string, attrs: string, on?: boolean, radio = false) =>
    `<button class="row${on ? ' on' : ''}" role="${on === undefined ? 'menuitem' : radio ? 'menuitemradio' : 'menuitemcheckbox'}"${on === undefined ? '' : ` aria-checked="${on}"`}${attrs}><i aria-hidden="true">✓</i><span>${esc(name)}</span>${keys ? `<em>${esc(keys)}</em>` : ''}</button>`;
  const go = (href: string) => ` data-go="${href.startsWith('http') ? href : root + href}"`;
  const pop = (id: string, title: string, rows: string[], tabs = '') =>
    `<div class="pop" id="pop-${id}" role="menu" aria-label="${esc(title)}" hidden><b class="ptitle" aria-hidden="true">${esc(title)}</b>${tabs}<div class="scroll">${rows.join('')}</div><b class="pfilter" hidden></b></div>`;
  const keysOf = (name: string) => f.commands.find((c) => c.name === name)?.keys ?? '';
  /** A row for one of kalipso-cli's commands, which must still exist. */
  const command = (name: string, attrs: string) => {
    const c = f.commands.find((c) => c.name === name);
    if (!c) throw new Error(`src/ui/commands.rs has no "${name}": update its popover row in site/src/html.ts.`);
    return row(name, c.keys, attrs);
  };
  const t = f.text;
  /** Runs `cmd` on the docs' panes, or else opens the docs on it. */
  const here = (cmd: string, check = '') => (docs ? ` data-cmd="${cmd}"${check && ` data-check="${check}"`}` : go('docs/cli/#layout'));
  const pops: Record<string, string> = {
    keys: pop(
      'keys',
      docs ? 'Keys in the docs' : 'Keys',
      KEYS.filter(([, , , onlyDocs]) => docs || !onlyDocs).map(([name, keys, cmd]) => row(name, keys, cmd ? ` data-cmd="${cmd}"` : '')),
    ),
    project: pop('project', 'Project: kalipso', [
      row(t.SHELL, '', go('docs/cli/#the-footer')),
      ...['Open another folder: the welcome', 'New project tab: the welcome', 'New window: the welcome'].map((name) => command(name, go('docs/cli/#the-footer'))),
      ...[t.NEW_PROJECT, t.CLONE, t.RUN_TASK, t.REVEAL_ROOT, t.COPY_ROOT].map((name) => row(name, '', go('docs/cli/#the-footer'))),
      command('New terminal tab', go('docs/agents/#opening-a-session')),
    ]),
    claude: pop('claude', 'Claude: model and effort are for new tabs', [
      ...f.commands.filter((c) => c.place === 'Pane(Focus::Claude)').map((c) => row(c.name, c.keys, go('docs/agents/#opening-a-session'))),
      ...f.models.map((m) => row(`Model: ${m}`, '', go('docs/agents/#models'), m === f.model, true)),
      ...f.efforts.map((e) => row(`Effort: ${e}`, '', go('docs/agents/#models'), e === f.effort, true)),
      row(t.AI_COMPLETE, '', go('docs/editor/#suggestions-as-you-type'), false),
    ]),
    skills: pop(
      'skills',
      'Skills: what each agent types to call one',
      f.skills.map((s) => row(s.label, s.call ? s.call.replace('{}', 'name') : 'no call', go('docs/agents/#skills'))),
    ),
    git: pop(
      'git',
      '⎇ main',
      f.commands.filter((c) => /^Left\((?!0\))/.test(c.place)).map((c) => row(c.name, c.keys, go('docs/git/'))),
    ),
    layout: pop('layout', 'Layout', [
      row('Next tab, on into the next pane', keysOf('Next tab, on into the next pane'), here('next')),
      row('Previous tab, back into the previous pane', keysOf('Previous tab, back into the previous pane'), here('prev')),
      row(t.ZOOM, keysOf(t.ZOOM), here('zoom', 'zoom'), false),
      row(t.SHOW_FILES, 'Ctrl+B', here('files', 'files'), true),
      row(t.SHOW_TERMINAL, '', here('term', 'term'), true),
      ...f.layouts.map((l, i) => row(l.name, '', docs ? ` data-layout="${i}" data-files="${l.files}" data-term="${l.term}" data-check="layout"` : go('docs/cli/#layout'), i === 0, true)),
      row(t.SHOW_HIDDEN, '', go('docs/files/#what-the-tree-shows'), true),
      row(t.SHOW_QUOTES, '', go('privacy/'), true),
    ]),
    theme: pop('theme', 'Theme and accent color', [
      ...f.themes.map((th) => row(`Theme: ${th.name}`, '', ` data-theme="${esc(th.name)}" data-bg="${th.bg}" data-fg="${th.fg}" data-cursor="${th.accent}"${th.grad ? ` data-grad="${th.grad.join(' ')}"` : ''}`, false, true)),
      ...[{ name: 'Cursor', color: '' }, ...f.accents].map((a) =>
        row(`Accent: ${a.name === 'Cursor' ? 'the theme’s cursor' : a.name}`, '', ` data-accent="${a.name}" data-color="${a.color}"`, false, true),
      ),
    ]),
    stats: pop(
      'stats',
      'Stats: kalipso',
      f.stats.map(([label, value, href]) => row(label.padEnd(13) + value, '', go(href))),
      statsTabs(f.statsTabs),
    ),
    kalipso: pop('kalipso', `Kalipso v${f.version}`, [
      row(t.AUTO_UPDATE, '', go('docs/installation/#updates'), true),
      row('Changelog', '', go('changelog/')),
      row('Release notes on GitHub', '', go(`${GITHUB}/releases/latest`)),
    ]),
  };
  const missing = f.footer.filter((b) => b.pop && !pops[b.pop]);
  if (missing.length) throw new Error(`kalipso-cli's footer has ${missing.map((b) => b.label).join(', ')}, which the site's doesn't: add its popover to popovers() in site/src/html.ts.`);
  return Object.values(pops).join('\n');
}

/** The tabs of charts main.ts can measure in a browser, after Repo's rows. */
const CHART_TABS = ['Machine', 'Kalipso'];

/** The Stats popover's tab row, and the room for its charts. */
function statsTabs(tabs: string[]) {
  const unknown = tabs.slice(1).filter((t) => !CHART_TABS.includes(t));
  if (unknown.length) throw new Error(`kalipso-cli's Stats popover has ${unknown.join(', ')}, which the site's doesn't: add its charts to main.ts and CHART_TABS in site/src/html.ts.`);
  const row = tabs.map((t, i) => `<button role="tab" aria-selected="${i === 0}"${i === 0 ? ' class="on"' : ''} data-stab="${t}">${t}</button>`).join('');
  return `<div class="ptabs" role="tablist" aria-label="Stats">${row}</div><div class="tiles" hidden></div>`;
}

/** Docs and tutorials: the three panes of kalipso-cli. */
export function ide(f: Facts, root: string, page: Page, pages: Page[]) {
  const group = (g: Page['group']) =>
    `<li class="dir">▾ ${g}/</li>` +
    pages
      .filter((p) => p.group === g)
      .map(
        (p) =>
          `<li><a href="${root}${p.url}"${p === page ? ' class="on" aria-current="page"' : ''} data-title="${esc(p.title)}">${esc(p.file)}</a></li>`,
      )
      .join('');
  const outline = page.outline
    .filter((h) => h.level > 1)
    .map((h) => `<li class="l${h.level}"><a href="#${h.id}">${esc(h.head)}</a></li>`)
    .join('');
  const i = pages.indexOf(page);
  const [prev, next] = [pages[i - 1], pages[i + 1]];
  const pager =
    (prev ? `<a class="prev" href="${root}${prev.url}"><i>← Alt+PgUp</i>${esc(prev.title)}</a>` : '<span></span>') +
    (next ? `<a class="next" href="${root}${next.url}"><i>Alt+PgDn →</i>${esc(next.title)}</a>` : '');
  const edit = page.src
    ? `<a class="edit" href="${GITHUB}/edit/main/docs/${page.src}">Edit ${esc(page.src)} on GitHub ↗</a>`
    : '';
  return `<main class="ide" id="main">
  <section class="pane files" data-pane="1" aria-label="Explorer">
    <b class="ptitle"><span>1</span> Explorer</b>
    <div class="ptabs" role="tablist"><button role="tab" class="on" data-tab="tree">Files</button><button role="tab" data-tab="outline">Outline</button></div>
    <div class="pbody" tabindex="-1">
      <ul class="tree" data-tab="tree">${group('docs')}${group('tutorials')}</ul>
      <ol class="outline" data-tab="outline" hidden>${outline || '<li class="none">No sections</li>'}</ol>
    </div>
  </section>
  <div class="gutter" data-resize="1" aria-hidden="true"></div>
  <section class="pane editor on" data-pane="2" aria-label="Editor">
    <b class="ptitle"><span>2</span> Editor</b>
    <b class="pname">kalipso</b>
    <div class="ptabs etabs" data-file="${esc(page.file)}" data-url="${page.url}" data-title="${esc(page.title)}"></div>
    <div class="pbody" tabindex="-1">
      <article class="doc">${page.html}</article>
      <nav class="pager" aria-label="Pages">${pager}</nav>
      ${edit}
      <footer class="colophon"><nav aria-label="Fine print">${LEGAL.map(([ic, label, href]) => `<a href="${root}${href}">${icon(ic)}${label}</a>`).join('')}</nav>${builtBy()}</footer>
    </div>
  </section>
  <div class="gutter" data-resize="3" aria-hidden="true"></div>
  <section class="pane term" data-pane="3" aria-label="Terminal">
    <b class="ptitle"><span>3</span> Terminal</b>
    <div class="ptabs"><button class="on">docs-shell</button><button class="close" data-cmd="term" aria-label="Close the terminal">×</button></div>
    <div class="pbody shell" tabindex="-1">
      <div class="out" id="out" aria-live="polite"></div>
      <label class="line"><span class="ps1">~/docs <b>❯</b></span><input id="sh" autocomplete="off" spellcheck="false" aria-label="Docs shell, type help"></label>
    </div>
  </section>
</main>`;
}

const agentRows = (f: Facts) =>
  f.agents
    .map(
      (a, i) =>
        `<li><button data-agent="${i}" data-program="${esc(a.program)}" data-install="${esc(a.install)}"${i === 1 ? ' class="on"' : ''}><b>${a.key}</b>${esc(a.label)}</button></li>`,
    )
    .join('');

const agentPanels = (f: Facts) =>
  f.agents
    .map((a, i) => {
      const runs = i === 0 ? 'your login shell' : i === 1 ? 'claude --model claude-opus-5-5 --effort xhigh' : a.program;
      const note =
        i === 0
          ? 'A plain terminal, next to your agents.'
          : i === 1
            ? 'The first tab of every project. Each new Claude tab starts on the model and effort set in the Claude popover, so two can run different ones. Without Claude Code it offers Anthropic’s installer, then asks you to log in. Kalipso never sees your credentials.'
            : `If <code>${esc(a.program)}</code> is missing, its tab offers this installer and runs it only if you type y.${a.program === 'amp' ? ' Reopened Amp tabs start a new thread.' : ''}`;
      const install = a.install ? `<div class="code" data-lang="installer"><pre><code>${esc(a.install)}</code></pre></div>` : '';
      return `<article data-panel="${i}"${i === 1 ? '' : ' hidden'}><h3><span>${a.key}</span>${esc(a.label)}</h3><dl><dt>runs</dt><dd><code>${esc(runs)}</code></dd><dt>keys</dt><dd>Alt+T, then ${a.key}</dd></dl>${install}<p>${note}</p></article>`;
    })
    .join('');

const themeCards = (f: Facts) =>
  f.themes
    .map(
      (t) => `<button class="tcard" data-theme="${esc(t.name)}" style="--tb:${t.bg};--tf:${t.fg};--tc:${t.cursor}${t.grad ? `;--tg:linear-gradient(${t.grad.join(', ')})` : ''}">
  <span class="tbar"><i></i><i></i><i></i>${esc(t.name)}</span>
  <span class="tline"><b>~/sea</b> ❯ cargo run<em></em></span>
  <span class="tdots">${f.palette.slice(1, 7).map((c) => `<i style="background:${c}"></i>`).join('')}</span>
</button>`,
    )
    .join('');

/** Some of the languages the editor highlights, all from bat's grammars (two-face in Cargo.toml). */
const LANGUAGES = [
  'Rust', 'Python', 'TypeScript', 'TSX', 'JavaScript', 'Go', 'C', 'C++', 'C#', 'Java', 'Kotlin', 'Swift',
  'Zig', 'Ruby', 'PHP', 'Lua', 'Elixir', 'Erlang', 'Haskell', 'OCaml', 'F#', 'Scala', 'Clojure', 'Dart',
  'Julia', 'R', 'Nim', 'Crystal', 'Odin', 'Solidity', 'Bash', 'Fish', 'SQL', 'GraphQL', 'HTML', 'CSS',
  'SCSS', 'Vue', 'Svelte', 'JSON', 'YAML', 'TOML', 'XML', 'Markdown', 'Dockerfile', 'Makefile', 'CMake',
  'Terraform', 'Nix', 'Protobuf', 'GLSL', 'WGSL', 'LaTeX', 'Typst', 'Elm', 'Perl', 'Groovy', 'Verilog',
  'Fortran', 'Assembly',
];
/** How many the editor highlights: a unit test in tests/unit/editor.rs keeps it true. */
const LANGUAGE_COUNT = 180;

/** The home page's feature cards: [box title, icon, heading, text, ASCII art]. */
const features = (f: Facts): [string, Icon, string, string, string][] => {
  const [major, minor] = f.version.split('.').map(Number);
  const before = `${major}.${Math.max(0, minor - 1)}.0`;
  return [
  [
    'git',
    'git',
    'Git, without leaving',
    'The Changes tab lists every changed file with its +/− lines. History draws the branch graph. Compare branches, cherry-pick a commit, take a file from another branch.',
    `<b class="a">◉</b> feat(wave): height param  <i>now</i>
<b class="m">│</b> <b class="y">●</b> fix(sea): keep level   <i>2h</i>
<b class="m">├─╯</b>
<b class="g">●</b> feat: first waves        <i>1d</i>`,
  ],
  [
    'claude',
    'sparkle',
    'Claude sees your editor',
    'Claude Code connects as the IDE: it sees the open file and selection. Alt+K mentions them. Its edits arrive as diffs you accept with Ctrl+S.',
    `<i>&gt;</i> @src/wave.rs<b class="a">#L4-9</b> make the
  swell configurable
<b class="r">- pub fn swell(x: f32)</b>
<b class="g">+ pub fn swell(x: f32, height: f32)</b>`,
  ],
  [
    'ask',
    'chat',
    'Ask in place',
    'Ctrl+K asks Claude about the selection, right by the cursor. Tab switches to Edit: the rewrite lands as one step Ctrl+Z undoes. On a line with a problem, it offers the fix.',
    `<b class="a">Ask</b> <i>Edit · Tab switches</i>
<i>&gt;</i> why f32 for the height?
<b class="g">Waves need fractions,</b>
<b class="g">and f32 is plenty.</b>`,
  ],
  [
    'commit',
    'check',
    'Commits, written for you',
    'Press c and Claude groups your changes into Conventional Commits, one per feature or fix, with no AI attribution. P writes the pull request, r reviews.',
    `<b class="g">feat</b>(wave): take the height
<b class="y">fix</b>(sea): keep the horizon
<b class="b">docs</b>: explain the tides
<i>y commits · Esc cancels</i>`,
  ],
  [
    'find',
    'search',
    'Find anything',
    'Ctrl+P finds a file from a few letters of its name. Alt+F searches the text of the whole project. Both skip gitignored and private files.',
    `<b class="a">Ctrl+P</b> wav<b class="a">▏</b>
<b class="a">›</b> src/<b class="y">wav</b>e.rs
  tests/<b class="y">wav</b>es.rs
<i>2 of 6 files</i>`,
  ],
  [
    'preview',
    'eye',
    'Previews, not just text',
    'Markdown opens the way GitHub renders it, and SVGs and images as pictures. The Preview and Code buttons at the top right, or Alt+V, flip a file to its text.',
    `README.md        <b class="a">Preview</b> <i>Code</i>
<b class="a">Kalipso</b>
<i>─────────────────────────</i>
<b class="g">☑</b> agents  <b class="g">☑</b> themes  <i>☐ vim</i>`,
  ],
  [
    'safe',
    'shield',
    'Safe to open anything',
    'Language servers run project code, so each asks first. Git never runs programs a repository’s own config names. Claude Code keeps your permission mode.',
    `<b class="y">?</b> Start rust-analyzer for
  this project? <b class="a">y</b>/n
<i>rust · python · ts · go · c</i>
<b class="g">✓</b> no hooks, no filters`,
  ],
  [
    'update',
    'refresh',
    'Updates itself',
    'It checks for a release every hour, asks once you pause with nothing unsaved, then reopens in the same folder with Claude’s conversation intact.',
    `<b class="y">Update and reopen?</b>
  v${before} <b class="a">→</b> v${f.version}
  <b class="a">y</b> install · <b>n</b> later
<b class="g">✓</b> checksum verified`,
  ],
  [
    'footer',
    'gauge',
    'A footer with opinions',
    'Popovers for keys, Claude’s model and effort, every agent’s skills, git, layout, theme and project stats, plus live market quotes, because a build is a good time to check the VIX.',
    `<b>Keys▴</b> <b>Claude▴</b> <b>Skills▴</b> <b>Git▴</b>
<i>VIX</i> 14.2 <b class="g">▲</b> <i>BTC</i> <b class="r">▼</b>
<b class="m">⎇</b> main <b class="g">↑1</b> <i>·</i> v${f.version}`,
  ],
  ];
};

/** The home page. */
export function home(f: Facts, root: string) {
  return `<main id="main">
<section class="hero">
  <canvas class="sea" id="sea" aria-hidden="true"></canvas>
  <div class="sky">
    <p class="boot" aria-hidden="true"><span id="boot"></span><em class="cursor"></em></p>
    <h1 class="title">Kalipso</h1>
    <p class="lede">The multi-agent IDE that lives in your terminal.</p>
    <p class="sub">Files, an editor, git and every coding agent you use, side by side: <b>Claude Code</b>, <b>Codex</b>, <b>Antigravity CLI</b>, <b>OpenCode</b>, <b>Copilot CLI</b> and seven more. Run as many sessions as you like, each with its own model and skills.</p>
  </div>
  <div class="island" id="install">
    ${installer('hero')}
    <div class="ctas">
      <a class="btn primary" href="${root}docs/">${icon('book')}Read the docs</a>
      <a class="btn" href="#tour">${icon('play')}Take the tour</a>
      <a class="btn" href="${root}tutorials/">${icon('terminal')}Tutorials</a>
    </div>
    <ul class="trust">
      <li>${icon('scale')}MIT licensed</li>
      <li>${icon('cog')}Written in Rust</li>
      <li>${icon('eyeoff')}No telemetry</li>
      <li>${icon('window')}Linux · macOS · Windows</li>
    </ul>
  </div>
  <p class="epigraph">In the <i>Odyssey</i>, Calypso kept Odysseus on her island for seven years.<br>Kalipso just keeps you in your terminal.</p>
</section>

<section class="block" id="tour">
  <b class="ptitle"><span>1</span> tour</b>
  <header class="head"><h2>Watch it work.</h2><p>One real flow, replayed: find a file, hand it to Claude, accept the diff, let Claude write the commit, open another tab. Every key on screen is the real one.</p></header>
  <div class="demo" id="demo">
    <div class="screen" id="screen">
      <div class="dp" data-p="1"><b class="dt">1 Explorer</b><div class="dtabs"></div><pre class="dbody"></pre></div>
      <div class="dp" data-p="2"><b class="dt">2 Editor</b><b class="dname">tide</b><div class="dtabs"></div><pre class="dbody"></pre></div>
      <div class="dp" data-p="3"><b class="dt">3 Terminal</b><div class="dtabs"></div><pre class="dbody"></pre></div>
      <div class="dfoot"></div>
      <div class="dpop" hidden></div>
      <div class="dkey" aria-hidden="true"></div>
    </div>
    <div class="dctl">
      <button class="play" id="play" aria-label="Pause">❚❚</button>
      <ol class="chapters" id="chapters"></ol>
      <p class="caption" id="caption" aria-live="polite"></p>
    </div>
  </div>
</section>

<section class="block" id="agents">
  <b class="ptitle"><span>2</span> agents</b>
  <header class="head"><h2>Many agents.<br>Many sessions.</h2><p>Not one assistant: as many sessions as you like, each with the agent, model and skills its task needs. Claude Code on Opus refactors while a second Claude tab on Haiku answers questions and Codex fixes a test on its own branch. Alt+T opens a tab and asks what to run; press a key here to look one up.</p></header>
  <div class="agents">
    <div class="menu" role="group" aria-label="New tab: pick a program">
      <b class="ptitle">New tab</b>
      <ol>${agentRows(f)}</ol>
      <p class="hint"><kbd>1</kbd>–<kbd>d</kbd> pick <kbd>↑</kbd><kbd>↓</kbd> move</p>
    </div>
    <div class="agent" aria-live="polite">${agentPanels(f)}</div>
  </div>
  <ul class="pillars">
    <li data-reveal><b>${icon('terminal')}tools</b>Twelve agents’ own CLIs and plain shells, mixed freely, two tabs of one agent included. Each runs unmodified, with your login, settings, MCP servers and permission rules.</li>
    <li data-reveal><b>${icon('cpu')}models</b>The Claude popover sets the model and effort each new Claude tab starts with, from Fable 5.2 to Haiku 5.5 and low to max. The other agents use their own models and providers.</li>
    <li data-reveal><b>${icon('wand')}skills</b>The Skills popover lists every agent’s skills, types one into the right tab (<code>/name</code>, <code>$name</code>, <code>@name</code>…) and turns them on or off in each agent’s own settings.</li>
    <li data-reveal><b>${icon('layers')}sessions</b>Reopen Kalipso and Claude’s tabs resume their conversations, and each other agent’s first tab its last session. Give each a worktree, then compare and cherry-pick their branches.</li>
  </ul>
</section>

<section class="block" id="themes">
  <b class="ptitle"><span>3</span> themes</b>
  <header class="head"><h2>${f.themes.length} themes.<br>Try one on.</h2><p>The Kalipso window’s ${f.themes.length} themes, ${f.themes.filter((t) => t.grad).length} of them gradients, also in kalipso-cli’s Theme popover, where they recolor Claude Code and your shells too. Hover to preview this page, click to keep it.</p></header>
  <div class="tgrid" id="tgrid">${themeCards(f)}</div>
</section>

<section class="block" id="features">
  <b class="ptitle"><span>4</span> features</b>
  <header class="head"><h2>Everything,<br>in reach.</h2><p>What VS Code and Cursor put in sidebars, Kalipso puts one Alt key away.</p></header>
  <div class="fgrid">
    ${features(f).map(([id, ic, title, text, art]) => `<article class="feature" data-reveal><b class="ptitle">${id}</b><pre aria-hidden="true">${art}</pre><h3>${icon(ic)}${title}</h3><p>${text}</p></article>`).join('')}
  </div>
</section>

<section class="block" id="languages">
  <b class="ptitle"><span>5</span> languages</b>
  <header class="head"><h2>Every language.<br>Read well.</h2><p>The editor highlights over ${LANGUAGE_COUNT} languages and file formats with bat’s grammars, in the colors of your theme, and knows files such as Dockerfile and Makefile by name. Markdown and SVG open as a preview you can flip to code, and images open as pictures.</p></header>
  <ul class="langs">${LANGUAGES.map((l) => `<li>${esc(l)}</li>`).join('')}<li class="more">and ${LANGUAGE_COUNT - LANGUAGES.length} more</li></ul>
  <ul class="pillars">
    <li data-reveal><b>${icon('braces')}highlighting</b>Over ${LANGUAGE_COUNT} grammars, from Rust to Zig and TOML to Terraform, found by extension, by file name or by the first line.</li>
    <li data-reveal><b>${icon('plug')}language servers</b>Go to definition and problems for Rust, Python, TypeScript and JavaScript, Go and C/C++. Each asks before it starts, because it runs the project’s code.</li>
    <li data-reveal><b>${icon('file')}markdown</b>A preview the way GitHub renders it: headings, tables, task lists, alerts and highlighted code. It follows your unsaved edits.</li>
    <li data-reveal><b>${icon('image')}pictures</b>SVG, PNG, JPEG, GIF, WebP, BMP and ICO, fitted to the pane: real pixels in WezTerm, kitty and iTerm2, half blocks elsewhere.</li>
  </ul>
</section>

<section class="block" id="programs">
  <b class="ptitle"><span>6</span> programs</b>
  <header class="head"><h2>Two programs,<br>one idea.</h2><p>Use them together, or bring kalipso-cli to the terminal you already love.</p></header>
  <div class="programs">
    <article data-reveal><h3>${icon('window')}Kalipso</h3><p>The desktop terminal: WezTerm with a curated config, ${f.themes.length} live-switchable themes, gradients included, and FiraCode Nerd Font. It opens kalipso-cli in the folder you start it from. Nothing else to install.</p>
      <dl><dt>Linux x86_64</dt><dd class="ok">tested by hand</dd><dt>macOS, Apple silicon</dt><dd>built in CI, not yet tried by hand</dd><dt>Windows x86_64</dt><dd>built in CI, not yet tried by hand</dd></dl></article>
    <article data-reveal><h3>${icon('terminal')}kalipso-cli</h3><p>The IDE itself, in any terminal: project files, git changes and history, an editor that highlights over ${LANGUAGE_COUNT} languages and previews Markdown, SVG and images, language servers, and as many sessions of Claude Code, eleven other coding agents and terminals as you like.</p>
      <dl><dt>Linux x86_64</dt><dd class="ok">tested by hand</dd><dt>macOS, Apple silicon</dt><dd class="ok">test suite passes</dd><dt>Windows</dt><dd>through WSL</dd></dl></article>
  </div>
</section>

<section class="block" id="credits">
  <b class="ptitle"><span>7</span> credits</b>
  <header class="head"><h2>Built with<br>Ratatui &amp; WezTerm.</h2><p>Kalipso stands on two open-source projects, both MIT-licensed. Thank you to their authors and contributors.</p></header>
  <div class="programs credits">
    <article data-reveal><a href="https://ratatui.rs"><img src="${root}ratatui.svg" width="64" height="64" alt="Ratatui logo"></a><h3><a href="https://ratatui.rs">Ratatui</a></h3><p>The Rust library for terminal user interfaces. kalipso-cli draws every pane, tab, popover and the footer with it.</p><p class="links"><a href="https://ratatui.rs">ratatui.rs ↗</a> <a href="https://github.com/ratatui/ratatui">GitHub ↗</a></p></article>
    <article data-reveal><a href="https://wezterm.org"><img src="${root}wezterm.svg" width="64" height="64" alt="WezTerm logo"></a><h3><a href="https://wezterm.org">WezTerm</a></h3><p>Wez Furlong’s GPU-accelerated terminal emulator. The Kalipso desktop program is WezTerm, with its own configuration, themes and font.</p><p class="links"><a href="https://wezterm.org">wezterm.org ↗</a> <a href="https://github.com/wezterm/wezterm">GitHub ↗</a></p></article>
  </div>
</section>

<section class="finale">
  <h2>Stay a while.</h2>
  ${sea()}
  <p>MIT-licensed, made in the open, and no account needed.</p>
  <div class="ctas">
    <a class="btn primary" href="${root}install/">${icon('download')}Install</a>
    <a class="btn" href="${root}docs/">${icon('book')}Docs</a>
    <a class="btn" href="${root}tutorials/">${icon('terminal')}Tutorials</a>
    <a class="btn" href="${GITHUB}">${icon('github')}GitHub ↗</a>
  </div>
</section>
</main>`;
}

/** The OS picker with its install command; main.ts picks the visitor's OS. */
export function installer(id: string) {
  const os: [string, string, string, string, string[]][] = [
    ['linux', 'Linux', INSTALL.unix, 'Installs Kalipso and kalipso-cli to your home folder, checks each download’s SHA-256, and keeps both up to date.', [
      'Downloads the latest release for Linux x86_64 from GitHub',
      'Checks it against its published SHA-256',
      'Puts Kalipso in <code>~/.local/lib/kalipso</code>, with a menu entry',
      'Adds <code>kalipso</code> to <code>~/.local/bin</code>, and that folder to your PATH',
      'Installs kalipso-cli the same way, which the window opens',
    ]],
    ['macos', 'macOS', INSTALL.unix, 'Apple silicon. Installs Kalipso.app in ~/Applications and kalipso-cli in ~/.local/bin, and keeps both up to date.', [
      'Downloads the latest release for Apple silicon from GitHub',
      'Checks it against its published SHA-256',
      'Puts <code>Kalipso.app</code> in <code>~/Applications</code>',
      'Adds <code>kalipso</code> to <code>~/.local/bin</code>, and that folder to your PATH',
      'Installs kalipso-cli the same way, which the window opens',
    ]],
    ['windows', 'Windows', INSTALL.windows, 'In PowerShell. Installs the Kalipso window; kalipso-cli itself runs in WSL.', [
      'Downloads the latest release for Windows x86_64 from GitHub',
      'Checks it against its published SHA-256',
      'Puts Kalipso in <code>%LOCALAPPDATA%\\Programs\\Kalipso</code>',
      'Adds a Start menu entry, and <code>kalipso</code> to your PATH',
      'For kalipso-cli, run the CLI-only line in a WSL terminal',
    ]],
    ['cli', 'CLI only', INSTALL.cli, 'Just the terminal IDE, for the terminal you already use. Linux, macOS, or WSL.', [
      'Downloads the latest kalipso-cli and checks its SHA-256',
      'Prebuilt for Linux x86_64 (glibc 2.39+) and Apple silicon',
      'Anywhere else, builds it from source, with a temporary Rust if needed',
      'Installs it to <code>~/.local/bin</code>, and adds that folder to your PATH',
    ]],
  ];
  return `<div class="installer" data-installer="${id}">
  <div class="os" role="tablist" aria-label="Your system">${os.map(([k, label]) => `<button role="tab" data-os="${k}">${label}</button>`).join('')}</div>
  ${os.map(([k, , cmd, note, does]) => `<div class="cmd" data-os="${k}" hidden><div class="code" data-lang="${k === 'windows' ? 'powershell' : 'sh'}"><pre><code><b class="ps">${k === 'windows' ? 'PS&gt;' : '$'} </b>${esc(cmd)}</code></pre></div><p>${note}</p><ul class="does">${does.map((d, i) => `<li style="--i:${i}">${icon('check')}<span>${d}</span></li>`).join('')}</ul></div>`).join('')}
</div>`;
}

/** The install page. */
export function install(f: Facts, root: string) {
  return `<main id="main" class="install">
<section class="block intro">
  <b class="ptitle"><span>1</span> install</b>
  <h1 class="big">Install<em class="cursor"></em></h1>
  <p class="lede" id="os-guess">One line, then Kalipso keeps itself up to date.</p>
  ${installer('page')}
</section>

<section class="block">
  <b class="ptitle"><span>2</span> release</b>
  <header class="head"><h2>Or grab<br>the files.</h2><p>Every release has archives for each platform, each with its SHA-256 next to it. The installers check them for you.</p></header>
  <div class="assets" id="assets"><p class="muted">Asking GitHub for the latest release…</p></div>
  <div class="verify">
    <div><h3>Check a download</h3>
<div class="code" data-lang="sh"><pre><code><b class="c"># Linux</b>
sha256sum -c kalipso-cli-v${f.version}-x86_64-linux.tar.gz.sha256
<b class="c"># macOS</b>
shasum -a 256 -c kalipso-cli-v${f.version}-aarch64-macos.tar.gz.sha256</code></pre></div></div>
    <div><h3>From source</h3>
<div class="code" data-lang="sh"><pre><code>git clone ${GITHUB} && cd kalipso
cargo run --release -- path/to/project</code></pre></div><p class="muted">Rust 1.89 or newer.</p></div>
  </div>
</section>

<section class="block">
  <b class="ptitle"><span>3</span> after</b>
  <header class="head"><h2>Then what?</h2></header>
  <ol class="next">
    <li data-reveal><b>${icon('folder')}Open a project.</b> <code>kalipso ~/code/app</code> opens a window there; <code>kalipso-cli .</code> runs in the terminal you’re in.</li>
    <li data-reveal><b>${icon('users')}Meet your agents.</b> Kalipso starts on the Files tab, so <kbd>Alt</kbd>+<kbd>←</kbd> goes round to the Terminal pane, where Claude Code runs first. <kbd>Alt</kbd>+<kbd>T</kbd> adds Codex, OpenCode or any of ten more, each in its own tab, and a missing one offers its installer. Each logs in its own way, and Kalipso never sees those credentials.</li>
    <li data-reveal><b>${icon('book')}Learn the panes.</b> The <a href="${root}tutorials/">tutorials</a> take ten minutes each. <kbd>F1</kbd> lists every command.</li>
    <li data-reveal><b>${icon('refresh')}Forget about updates.</b> They arrive on their own, once you say yes. <a href="${root}docs/installation/#updates">How updates work</a> · <a href="${root}docs/installation/#uninstalling">Uninstalling</a> · <a href="${root}changelog/">What changed</a></li>
  </ol>
</section>
</main>`;
}
