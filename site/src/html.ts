// The site's page templates. build.ts fills them; main.ts and home.ts bring them to life.

/** accent is the cursor, or the foreground when the cursor is too dark to read on bg. */
export type Theme = { name: string; bg: string; fg: string; cursor: string; accent: string };
export type Agent = { key: string; label: string; program: string; install: string };
export type Facts = {
  version: string;
  themes: Theme[];
  accents: { name: string; color: string }[];
  palette: string[];
  agents: Agent[];
};
export type Page = {
  url: string; // relative to the site root, like "docs/cli/"
  title: string;
  file: string; // its name in the Files pane
  src: string; // its Markdown under docs/, or "" when generated
  group: 'docs' | 'tutorials';
  summary: string;
  html: string;
  outline: { level: number; id: string; head: string }[];
};

export const GITHUB = 'https://github.com/alexcolls/kalipso';
const RAW = 'https://raw.githubusercontent.com/alexcolls/kalipso/main';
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
  tab: Tab;
  mode: string;
  body: string;
  bodyClass: string;
  scripts?: string[];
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
<meta property="og:title" content="${esc(o.title)}">
<meta property="og:description" content="${esc(o.desc)}">
<link rel="icon" href="${root}logo.svg" type="image/svg+xml">
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Fira+Code:wght@400;500;700&family=Instrument+Serif:ital@0;1&display=swap">
<link rel="stylesheet" href="${root}style.css">
<style>:root{${vars}}</style>
<script>try{const v=JSON.parse(localStorage.getItem('kalipso.vars')||'{}');for(const k in v)document.documentElement.style.setProperty('--'+k,v[k])}catch{}</script>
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
  <a class="gh" href="${GITHUB}">github ↗</a>
</header>
${o.body}
<footer class="foot">
  <span class="mode">${o.mode}</span>
  <button data-pop="keys" aria-haspopup="true">Keys <i>▴</i></button>
  <button data-pop="theme" aria-haspopup="true">Theme <i>▴</i></button>
  <button data-cmd="find">Search</button>
  ${o.bodyClass === 'docs' ? '<button data-cmd="files" class="files-btn">Files</button><button data-cmd="term">Terminal</button>' : ''}
  <span class="ticker" id="ticker" aria-live="off"></span>
  <a class="branch" href="${GITHUB}/tree/main">⎇ main</a>
  <a class="ver" id="ver" href="${GITHUB}/releases">v${f.version}</a>
</footer>
${popovers(f)}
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

export const KEYS: [string, string][] = [
  ['Alt+←/→', 'Previous / next tab, on across the panes'],
  ['Alt+1…9', 'A tab of the focused pane'],
  ['Alt+Z', 'Zoom the focused pane'],
  ['Ctrl+B', 'Hide / show the Files pane'],
  ['Ctrl+P or /', 'Search the docs'],
  ['F1', 'Every command'],
  ['Alt+PgUp/PgDn', 'Previous / next page'],
  ['Esc', 'Close a popup'],
];

function popovers(f: Facts) {
  const theme = f.themes
    .map(
      (t) =>
        `<button class="row" data-theme="${esc(t.name)}" data-bg="${t.bg}" data-fg="${t.fg}" data-cursor="${t.accent}">` +
        `<span class="sw" style="background:${t.bg};color:${t.fg};border-color:${t.cursor}">a</span>${esc(t.name)}<i>✓</i></button>`,
    )
    .join('');
  const accents = [{ name: 'Cursor', color: '' }, ...f.accents]
    .map(
      (a) =>
        `<button class="row" data-accent="${a.name}" data-color="${a.color}">` +
        `<span class="dot" style="background:${a.color || 'var(--cursor, var(--accent))'}"></span>${a.name === 'Cursor' ? "Theme's cursor" : a.name}<i>✓</i></button>`,
    )
    .join('');
  const keys = KEYS.map(([k, d]) => `<div class="row"><span class="k">${caps(k)}</span>${d}</div>`).join('');
  return `<div class="pop" id="pop-theme" role="menu" hidden><b class="ptitle">Theme</b><div class="scroll">${theme}<b class="sub">Accent</b>${accents}</div></div>
<div class="pop" id="pop-keys" role="menu" hidden><b class="ptitle">Keys</b><div class="scroll">${keys}<p class="note">The same keys as kalipso-cli.</p></div></div>`;
}

/** "Ctrl+P or /" as keycaps. */
export const caps = (combo: string) =>
  combo
    .split(' or ')
    .map((c) => c.split(/(?<=.)\+(?=.)/).map((k) => `<kbd>${esc(k)}</kbd>`).join('+'))
    .join(' <i>or</i> ');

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
  <section class="pane files" data-pane="1" aria-label="Files">
    <b class="ptitle"><span>1</span> Files</b>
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
      (t) => `<button class="tcard" data-theme="${esc(t.name)}" style="--tb:${t.bg};--tf:${t.fg};--tc:${t.cursor}">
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

const FEATURES: [string, string, string, string][] = [
  [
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
    'Claude sees your editor',
    'Claude Code connects as the IDE: it sees the open file and selection. Alt+K mentions them. Its edits arrive as diffs you accept with Ctrl+S.',
    `<i>&gt;</i> @src/wave.rs<b class="a">#L4-9</b> make the
  swell configurable
<b class="r">- pub fn swell(x: f32)</b>
<b class="g">+ pub fn swell(x: f32, height: f32)</b>`,
  ],
  [
    'commit',
    'Commits, written for you',
    'Press c and Claude groups your changes into Conventional Commits, one per feature or fix, with no AI attribution. P writes the pull request, r reviews.',
    `<b class="g">feat</b>(wave): take the height
<b class="y">fix</b>(sea): keep the horizon
<b class="b">docs</b>: explain the tides
<i>y commits · Esc cancels</i>`,
  ],
  [
    'preview',
    'Previews, not just text',
    'Markdown opens the way GitHub renders it, and SVGs and images as pictures. The Preview and Code buttons at the top right, or Alt+V, flip a file to its text.',
    `README.md        <b class="a">Preview</b> <i>Code</i>
<b class="a">Kalipso</b>
<i>─────────────────────────</i>
<b class="g">☑</b> agents  <b class="g">☑</b> themes  <i>☐ vim</i>`,
  ],
  [
    'safe',
    'Safe to open anything',
    'Language servers run project code, so each asks first. Git never runs programs a repository’s own config names. Claude Code keeps your permission mode.',
    `<b class="y">?</b> Start rust-analyzer for
  this project? <b class="a">y</b>/n
<i>rust · python · ts · go · c</i>
<b class="g">✓</b> no hooks, no filters`,
  ],
  [
    'update',
    'Updates itself',
    'It checks for a release every hour, asks once you pause with nothing unsaved, then reopens in the same folder with Claude’s conversation intact.',
    `<b class="y">Update and reopen?</b>
  v0.15.0 <b class="a">→</b> v0.16.0
  <b class="a">y</b> install · <b>n</b> later
<b class="g">✓</b> checksum verified`,
  ],
  [
    'footer',
    'A footer with opinions',
    'Popovers for keys, Claude’s model and effort, every agent’s skills, git, layout, theme and project stats, plus live market quotes, because a build is a good time to check the VIX.',
    `<b>Keys▴</b> <b>Claude▴</b> <b>Skills▴</b> <b>Git▴</b>
<i>VIX</i> 14.2 <b class="g">▲</b> <i>BTC</i> <b class="r">▼</b>
<b class="m">⎇</b> main <b class="g">↑1</b> <i>·</i> v0.16.0`,
  ],
];

/** The home page. */
export function home(f: Facts, root: string) {
  return `<main id="main">
<section class="hero">
  <canvas class="sea" id="sea" aria-hidden="true"></canvas>
  <div class="sky">
    <p class="boot" aria-hidden="true"><span id="boot"></span><em class="cursor"></em></p>
    <h1 class="title">Kalipso</h1>
    <p class="lede">The multi-agent IDE that lives in your terminal.</p>
    <p class="sub">Files, an editor, git and as many agent sessions as you like, side by side: <b>Claude Code</b>, <b>Codex</b>, <b>Antigravity CLI</b>, <b>OpenCode</b>, <b>Copilot CLI</b> and seven more, each with its own model and skills. Open source, written in Rust with Ratatui, and shipped in its own WezTerm.</p>
  </div>
  <div class="island" id="install">
    ${installer('hero')}
    <div class="ctas">
      <a class="btn primary" href="${root}docs/">Read the docs</a>
      <a class="btn" href="#tour">Take the tour ↓</a>
      <a class="btn" href="${root}tutorials/">Tutorials</a>
    </div>
  </div>
  <p class="epigraph">In the <i>Odyssey</i>, Calypso kept Odysseus on her island for seven years.<br>Kalipso just keeps you in your terminal.</p>
</section>

<section class="block" id="tour">
  <b class="ptitle"><span>1</span> tour</b>
  <header class="head"><h2>Watch it work.</h2><p>One real flow, replayed: find a file, hand it to Claude, accept the diff, let Claude write the commit, open another tab. Every key on screen is the real one.</p></header>
  <div class="demo" id="demo">
    <div class="screen" id="screen">
      <div class="dp" data-p="1"><b class="dt">1 Files</b><div class="dtabs"></div><pre class="dbody"></pre></div>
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
  <header class="head"><h2>Many agents.<br>Many sessions.</h2><p>Kalipso is multi-agent, not one assistant. Run as many sessions as you like side by side, each with the tool, model and skills its task needs: Claude Code on Opus refactoring, a second Claude tab on Haiku answering questions, Codex fixing a test on its own branch. Alt+T opens a tab and asks what to run in it. Press a key to look one up.</p></header>
  <div class="agents">
    <div class="menu" role="group" aria-label="New tab: pick a program">
      <b class="ptitle">New tab</b>
      <ol>${agentRows(f)}</ol>
      <p class="hint"><kbd>1</kbd>–<kbd>d</kbd> pick <kbd>↑</kbd><kbd>↓</kbd> move</p>
    </div>
    <div class="agent" aria-live="polite">${agentPanels(f)}</div>
  </div>
  <ul class="pillars">
    <li><b>tools</b>Twelve agents’ own CLIs and plain shells, mixed freely, two tabs of one agent included. Each runs unmodified, with your login, settings, MCP servers and permission rules.</li>
    <li><b>models</b>The Claude popover sets the model and effort each new Claude tab starts with, from Fable 5.2 to Haiku 5.5 and low to max. The other agents use their own models and providers.</li>
    <li><b>skills</b>The Skills popover lists every agent’s skills, types one into the right tab (<code>/name</code>, <code>$name</code>, <code>@name</code>…) and turns them on or off in each agent’s own settings.</li>
    <li><b>sessions</b>Reopen Kalipso and Claude’s tabs resume their conversations, and each other agent’s first tab its last session. Give each a worktree, then compare and cherry-pick their branches.</li>
  </ul>
</section>

<section class="block" id="themes">
  <b class="ptitle"><span>3</span> themes</b>
  <header class="head"><h2>Ten themes.<br>Try one on.</h2><p>The Kalipso window’s ten themes, also in kalipso-cli’s Theme popover, where they recolor Claude Code and your shells too. Hover to preview this page, click to keep it.</p></header>
  <div class="tgrid" id="tgrid">${themeCards(f)}</div>
</section>

<section class="block" id="features">
  <b class="ptitle"><span>4</span> features</b>
  <header class="head"><h2>Everything,<br>in reach.</h2><p>What VS Code and Cursor put in sidebars, Kalipso puts one Alt key away.</p></header>
  <div class="fgrid">
    ${FEATURES.map(([id, title, text, art]) => `<article class="feature"><b class="ptitle">${id}</b><pre aria-hidden="true">${art}</pre><h3>${title}</h3><p>${text}</p></article>`).join('')}
  </div>
</section>

<section class="block" id="languages">
  <b class="ptitle"><span>5</span> languages</b>
  <header class="head"><h2>Every language.<br>Read well.</h2><p>The editor highlights over ${LANGUAGE_COUNT} languages and file formats with bat’s grammars, in the colors of your theme, and knows files such as Dockerfile and Makefile by name. Markdown and SVG open as a preview you can flip to code, and images open as pictures.</p></header>
  <ul class="langs">${LANGUAGES.map((l) => `<li>${esc(l)}</li>`).join('')}<li class="more">and ${LANGUAGE_COUNT - LANGUAGES.length} more</li></ul>
  <ul class="pillars">
    <li><b>highlighting</b>Over ${LANGUAGE_COUNT} grammars, from Rust to Zig and TOML to Terraform, found by extension, by file name or by the first line.</li>
    <li><b>language servers</b>Go to definition and problems for Rust, Python, TypeScript and JavaScript, Go and C/C++. Each asks before it starts, because it runs the project’s code.</li>
    <li><b>markdown</b>A preview the way GitHub renders it: headings, tables, task lists, alerts and highlighted code. It follows your unsaved edits.</li>
    <li><b>pictures</b>SVG, PNG, JPEG, GIF, WebP, BMP and ICO, fitted to the pane: real pixels in WezTerm, kitty and iTerm2, half blocks elsewhere.</li>
  </ul>
</section>

<section class="block" id="programs">
  <b class="ptitle"><span>6</span> programs</b>
  <header class="head"><h2>Two programs,<br>one idea.</h2><p>Use them together, or bring kalipso-cli to the terminal you already love.</p></header>
  <div class="programs">
    <article><h3><span>&gt;_</span> Kalipso</h3><p>The desktop terminal: WezTerm with a curated config, ten live-switchable themes and FiraCode Nerd Font. It opens kalipso-cli in the folder you start it from. Nothing else to install.</p>
      <dl><dt>Linux x86_64</dt><dd class="ok">tested</dd><dt>macOS, Apple silicon</dt><dd>not run by hand</dd><dt>Windows x86_64</dt><dd>not run by hand</dd></dl></article>
    <article><h3><span>▦</span> kalipso-cli</h3><p>The IDE itself, in any terminal: project files, git changes and history, an editor that highlights over ${LANGUAGE_COUNT} languages and previews Markdown, SVG and images, language servers, and as many sessions of Claude Code, eleven other coding agents and terminals as you like.</p>
      <dl><dt>Linux x86_64</dt><dd class="ok">tested</dd><dt>macOS, Apple silicon</dt><dd>test suite passes</dd><dt>Windows</dt><dd>through WSL</dd></dl></article>
  </div>
</section>

<section class="block" id="credits">
  <b class="ptitle"><span>7</span> credits</b>
  <header class="head"><h2>Built with<br>Ratatui &amp; WezTerm.</h2><p>Kalipso stands on two open-source projects, both MIT-licensed. Thank you to their authors and contributors.</p></header>
  <div class="programs credits">
    <article><a href="https://ratatui.rs"><img src="${root}ratatui.svg" width="64" height="64" alt="Ratatui logo"></a><h3><a href="https://ratatui.rs">Ratatui</a></h3><p>The Rust library for terminal user interfaces. kalipso-cli draws every pane, tab, popover and the footer with it.</p><p class="links"><a href="https://ratatui.rs">ratatui.rs ↗</a> <a href="https://github.com/ratatui/ratatui">GitHub ↗</a></p></article>
    <article><a href="https://wezterm.org"><img src="${root}wezterm.svg" width="64" height="64" alt="WezTerm logo"></a><h3><a href="https://wezterm.org">WezTerm</a></h3><p>Wez Furlong’s GPU-accelerated terminal emulator. The Kalipso desktop program is WezTerm, with its own configuration, themes and font.</p><p class="links"><a href="https://wezterm.org">wezterm.org ↗</a> <a href="https://github.com/wezterm/wezterm">GitHub ↗</a></p></article>
  </div>
</section>

<section class="finale">
  <h2>Stay a while.</h2>
  <p>Kalipso is MIT-licensed and made in the open.</p>
  <div class="ctas">
    <a class="btn primary" href="${root}install/">Install</a>
    <a class="btn" href="${root}docs/">Docs</a>
    <a class="btn" href="${root}tutorials/">Tutorials</a>
    <a class="btn" href="${GITHUB}">GitHub ↗</a>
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
  ${os.map(([k, , cmd, note, does]) => `<div class="cmd" data-os="${k}" hidden><div class="code" data-lang="${k === 'windows' ? 'powershell' : 'sh'}"><pre><code><b class="ps">${k === 'windows' ? 'PS&gt;' : '$'} </b>${esc(cmd)}</code></pre></div><p>${note}</p><ul class="does">${does.map((d) => `<li>${d}</li>`).join('')}</ul></div>`).join('')}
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
    <li><b>Open a project.</b> <code>kalipso ~/code/app</code> opens a window there; <code>kalipso-cli .</code> runs in the terminal you’re in.</li>
    <li><b>Meet your agents.</b> Kalipso starts on the Files tab, so Alt+← goes round to the Terminal pane, where Claude Code runs first. Alt+T adds Codex, OpenCode or any of ten more, each in its own tab, and a missing one offers its installer. Each logs in its own way, and Kalipso never sees those credentials.</li>
    <li><b>Learn the panes.</b> The <a href="${root}tutorials/">tutorials</a> take ten minutes each. F1 lists every command.</li>
    <li><b>Forget about updates.</b> They arrive on their own, once you say yes. <a href="${root}docs/installation/#updates">How updates work</a> · <a href="${root}docs/installation/#uninstalling">Uninstalling</a></li>
  </ol>
</section>
</main>`;
}
