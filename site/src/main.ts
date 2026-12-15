// What every page does: themes, popovers, search, copy buttons, the installer's OS, and on docs pages
// kalipso-cli's three panes with their keys and the docs shell. Plain DOM, no framework.
export {};

const $ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document) => root.querySelector<T>(sel);
const $$ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document) => [...root.querySelectorAll<T>(sel)];
const ROOT = document.body.dataset.root ?? '';
const VERSION = document.body.dataset.version ?? '';
const REPO = 'nexow-ai/kalipso';
const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]!);
const store = {
  get<T>(key: string, fallback: T): T {
    try {
      return JSON.parse(localStorage.getItem(`kalipso.${key}`) ?? '') ?? fallback;
    } catch {
      return fallback;
    }
  },
  set(key: string, value: unknown) {
    try {
      localStorage.setItem(`kalipso.${key}`, JSON.stringify(value));
    } catch {}
  },
};
const go = (url: string) => (location.href = ROOT + url);
/** Whether every letter of q appears in s, in order. */
const fuzzy = (q: string, s: string) => {
  let i = 0;
  s = s.toLowerCase();
  for (const c of q.toLowerCase()) if (!(i = s.indexOf(c, i) + 1)) return false;
  return true;
};
const ago = (iso: string) => {
  const s = (Date.now() - Date.parse(iso)) / 1000;
  for (const [n, unit] of [[31536000, 'y'], [2592000, 'mo'], [86400, 'd'], [3600, 'h'], [60, 'min']] as const)
    if (s >= n) return `${Math.floor(s / n)}${unit} ago`;
  return 'just now';
};

// Links from the old single-page viewer, like #/cli.md#layout.
const old = location.hash.match(/^#\/([\w-]+)\.md(#.*)?$/);
if (old) location.replace(`${ROOT}docs/${old[1] === 'index' ? '' : `${old[1]}/`}${old[2] ?? ''}`);

// Sections that moved from Using kalipso-cli to pages of their own.
const MOVED: Record<string, string> = {
  'files-pane': 'files/',
  'commits-and-pull-requests': 'git/#commits-and-pull-requests',
  'comparing-branches': 'git/#comparing-branches',
  editor: 'editor/',
  'languages-previews-and-images': 'editor/#languages-previews-and-images',
  'ask-claude-in-the-editor': 'editor/#ask-claude-in-the-editor',
  'claude-code-and-the-editor': 'editor/#claude-code-and-the-editor',
  'terminal-pane-agents-and-shells': 'agents/',
  'many-sessions-each-its-own': 'agents/#many-sessions-each-its-own',
  'opening-a-session': 'agents/#opening-a-session',
};
const moved = location.pathname.endsWith('/docs/cli/') && MOVED[location.hash.slice(1)];
if (moved) location.replace(`${ROOT}docs/${moved}`);

// ---- Themes: those of src/ui/theme.rs, a gradient theme's gradient too, and an accent ----

type Names = { theme: string; accent: string };
const themeRows = $$('#pop-theme [data-theme]');
const accentRows = $$('#pop-theme [data-accent]');
let names: Names = store.get('names', { theme: themeRows[0]?.dataset.theme ?? '', accent: 'Cursor' });

function paint(n: Names, keep: boolean) {
  const t = (themeRows.find((r) => r.dataset.theme === n.theme) ?? themeRows[0]).dataset;
  const accent = accentRows.find((r) => r.dataset.accent === n.accent)?.dataset.color || t.cursor!;
  // The gradient is drawn behind the page, as the Kalipso window draws it behind the text.
  const grad = t.grad ? `linear-gradient(${t.grad.split(' ').join(', ')})` : 'none';
  const vars = { bg: t.bg!, fg: t.fg!, accent, cursor: t.cursor!, grad };
  for (const [k, v] of Object.entries(vars)) document.documentElement.style.setProperty(`--${k}`, v);
  $('meta[name=theme-color]')?.setAttribute('content', vars.bg);
  if (keep) {
    names = n;
    store.set('names', n);
    store.set('vars', vars);
  }
  for (const r of $$('[data-theme]')) r.classList.toggle('on', r.dataset.theme === names.theme);
  for (const r of accentRows) r.classList.toggle('on', r.dataset.accent === names.accent);
  for (const r of [...themeRows, ...accentRows]) r.setAttribute('aria-checked', String(r.classList.contains('on')));
  document.dispatchEvent(new CustomEvent('kalipso:theme'));
}
paint(names, false);
const pick = (el: HTMLElement): Names => ({
  theme: el.dataset.theme ?? names.theme,
  accent: el.dataset.accent ?? names.accent,
});
// Moving over a theme previews it, as in kalipso-cli's Theme popover; leaving puts yours back.
document.addEventListener('pointerover', (e) => {
  const el = (e.target as Element).closest<HTMLElement>('[data-theme],[data-accent]');
  if (el) paint(pick(el), false);
});
document.addEventListener('pointerout', (e) => {
  const to = e.relatedTarget as Element | null;
  if ((e.target as Element).closest('[data-theme],[data-accent]') && !to?.closest('[data-theme],[data-accent]')) paint(names, false);
});
document.addEventListener('focusin', (e) => {
  const el = (e.target as Element).closest<HTMLElement>('[data-theme],[data-accent]');
  if (el) paint(pick(el), false);
});

// ---- Footer popovers, as kalipso-cli's: a list above its button, a ✓ on what's set. Arrows or
// the mouse move the selection, typing filters, Enter or a click picks a row, and Esc or a click
// outside closes. A setting stays open so you can try another. ----

let openPop: HTMLElement | null = null;
let opener: HTMLElement | null = null;
let filter = '';
const shownRows = () =>
  openPop && !openPop.classList.contains('charts') ? $$<HTMLButtonElement>('.row', openPop).filter((r) => !r.hidden).sort((a, b) => Number(a.style.order) - Number(b.style.order)) : [];
/**
 * How well `q` matches `s`, or null if its letters aren't in it in order: kalipso-cli's
 * fuzzy_score, which favours runs of letters, word starts and short rows.
 */
function score(s: string, q: string): number | null {
  if (!q) return 0;
  [s, q] = [s.toLowerCase(), q.toLowerCase()];
  let [at, total, prev, run] = [0, 0, '', false];
  for (const c of s) {
    const matched = q[at] === c;
    if (matched) at++, (total += 1 + (run ? 4 : 0) + (/[\p{L}\p{N}]/u.test(prev) ? 0 : 6));
    [run, prev] = [matched, c];
  }
  if (at < q.length) return null;
  total += s.slice(s.lastIndexOf('/') + 1).includes(q) ? 40 : s.includes(q) ? 20 : 0;
  return total * 16 - [...s].length;
}
/** Whether a setting the docs' panes have is on, for its row's ✓. */
let isSet = (_check: string, _row: HTMLElement) => false;
function check() {
  for (const r of $$('[data-check]')) {
    const on = isSet(r.dataset.check!, r);
    r.classList.toggle('on', on);
    r.setAttribute('aria-checked', String(on));
  }
}
function togglePop(button: HTMLElement) {
  const pop = $(`#pop-${button.dataset.pop}`)!;
  const same = openPop === pop;
  closePop(same);
  if (same) return;
  check();
  pop.hidden = false;
  place(pop, button);
  button.setAttribute('aria-expanded', 'true');
  [openPop, opener] = [pop, button];
  setFilter('');
  // Starts on the current setting, as kalipso-cli's Theme popover does.
  (shownRows().find((row) => row.classList.contains('on') && row.dataset.theme) ?? shownRows()[0])?.focus();
  if (pop === statsPop) statsTo(statsTab);
}
/** Above its button, inside the window. */
function place(pop: HTMLElement, button: HTMLElement) {
  const r = button.getBoundingClientRect();
  pop.style.left = `${Math.max(8, Math.min(r.left, innerWidth - pop.offsetWidth - 8))}px`;
}
function closePop(refocus = true) {
  if (!openPop) return;
  openPop.hidden = true;
  openPop = null;
  stopSampling?.();
  for (const b of $$('[data-pop]')) b.setAttribute('aria-expanded', 'false');
  if (refocus) opener?.focus({ preventScroll: true });
  paint(names, false);
}
function setFilter(q: string) {
  if (!openPop) return;
  filter = q;
  const shown = $('.pfilter', openPop)!;
  shown.hidden = !q;
  shown.textContent = `filter: ${q}`;
  // Best first, as kalipso-cli ranks them; ties keep their order.
  const ranked = $$('.row', openPop).map((r, i) => ({ r, i, n: score($('span', r)!.textContent!, q) }));
  for (const { r, n } of ranked) r.hidden = n === null;
  ranked
    .filter(({ n }) => n !== null)
    .sort((a, b) => b.n! - a.n! || a.i - b.i)
    .forEach(({ r }, place) => (r.style.order = String(place)));
  const rows = shownRows();
  openPop.classList.toggle('none', !rows.length);
  rows[0]?.focus();
}
// The selection follows the mouse.
document.addEventListener('pointerover', (e) => {
  const row = (e.target as Element).closest<HTMLButtonElement>('.pop .row');
  if (row && document.activeElement !== row) row.focus({ preventScroll: true });
});

// ---- Stats' tabs, as kalipso-cli's: Repo's rows, then small charts measured once a second while
// the popover is open. A page sees less than kalipso-cli: Machine is your device as far as the
// browser tells, and Kalipso is this page. ----

/** A chart, or `lines` of text, under its value now. `max` 0 scales the chart to its values. */
type Tile = { title: string; value: string; detail: string; history?: number[]; max?: number; lines?: string[] };
const statsPop = $('#pop-stats')!;
const CHART = 18; // a chart's columns, as kalipso-cli's
const UNREAD = ["Its use can't be", 'read here'];
const NOTES: Record<string, string> = {
  Machine: 'Your device, as far as a web page can tell.',
  Kalipso: 'This page. kalipso-cli measures itself and its tabs.',
};
let statsTab = 'Repo';
let tiles: Record<string, Tile[]> | null = null;
let stopSampling: (() => void) | null = null;
const charts = new Map<string, number[]>();
/** Adds `value` to the chart `key`, and returns its values, the newest last. */
const chart = (key: string, value: number) => {
  const values = [...(charts.get(key) ?? []), value].slice(-CHART);
  charts.set(key, values);
  return values;
};
/** kalipso-cli's stats::size: at most four columns, like 999B, 1.0K, 420M or 16G. */
function size(bytes: number) {
  const units = ['B', 'K', 'M', 'G', 'T'];
  let [value, unit] = [bytes, 0];
  while (value >= 999.5 && unit < units.length - 1) [value, unit] = [value / 1024, unit + 1];
  return unit ? `${value < 9.95 ? value.toFixed(1) : value.toFixed(0)}${units[unit]}` : `${Math.round(bytes)}B`;
}
const cut = (text: string, width: number) => ([...text].length > width ? [...text].slice(0, width - 1).join('') + '…' : text);
/** `text` in lines of `width` at most, broken between words. */
const wrap = (text: string, width = CHART) =>
  text.split(/\s+/).reduce<string[]>((lines, word) => {
    const last = lines.length - 1;
    if (last >= 0 && lines[last].length + word.length < width) lines[last] += ` ${word}`;
    else lines.push(cut(word, width));
    return lines;
  }, []);
let gpuName: string | undefined;
/** The GPU's name, as WebGL tells it: "ANGLE (NVIDIA, NVIDIA GeForce …)" gives what's after the vendor. */
function gpu() {
  if (gpuName === undefined) {
    const gl = document.createElement('canvas').getContext('webgl');
    const info = gl?.getExtension('WEBGL_debug_renderer_info');
    const name = String((gl && gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER)) ?? '');
    gpuName = (/^ANGLE \([^,]*, ([^,(]+)/.exec(name)?.[1] ?? name).trim();
    gl?.getExtension('WEBGL_lose_context')?.loseContext();
  }
  return gpuName;
}
/** This page's downloads so far, itself included. */
const loads = () => performance.getEntriesByType('navigation').concat(performance.getEntriesByType('resource')) as PerformanceResourceTiming[];
const downloaded = () => loads().reduce((sum, e) => sum + e.transferSize, 0);

/** Both tabs' tiles, from what the last second measured. */
function sample(frames: number, busy: number, download: number): Record<string, Tile[]> {
  const nav = navigator as Navigator & { deviceMemory?: number; connection?: { downlink?: number; rtt?: number } };
  const heap = (performance as Performance & { memory?: { usedJSHeapSize: number } }).memory?.usedJSHeapSize;
  const { downlink, rtt } = nav.connection ?? {};
  const unread = (title: string, detail = '', lines = UNREAD): Tile => ({ title, value: 'n/a', detail, lines });
  const files = loads()
    .map((e) => ({ name: decodeURIComponent(new URL(e.name).pathname.replace(/\/$/, '/index.html').split('/').pop()!), bytes: e.encodedBodySize || e.transferSize }))
    .filter((f) => f.bytes)
    .sort((a, b) => b.bytes - a.bytes)
    .slice(0, 5);
  const all = loads();
  return {
    Machine: [
      unread('CPU', `${nav.hardwareConcurrency || '?'} cores`),
      unread('RAM', nav.deviceMemory ? size(nav.deviceMemory * 2 ** 30) : ''),
      unread('GPU', '', gpu() ? wrap(gpu()).slice(0, 4) : UNREAD),
      { title: 'Display', value: `${frames} fps`, detail: `${screen.width}×${screen.height}`, history: chart('fps', frames) },
      downlink === undefined ? unread('Download') : { title: 'Download', value: `${size(downlink * 125_000)}/s`, detail: 'estimate', history: chart('downlink', downlink) },
      rtt === undefined ? unread('Latency') : { title: 'Latency', value: `${rtt}ms`, detail: 'round trip', history: chart('rtt', rtt) },
    ],
    Kalipso: [
      { title: 'CPU', value: `${busy.toFixed(0)}%`, detail: 'main thread', history: chart('busy', busy) },
      heap === undefined ? unread('RAM') : { title: 'RAM', value: size(heap), detail: 'JS heap', history: chart('heap', heap) },
      { title: 'Download', value: `${size(download)}/s`, detail: `${size(downloaded())} in all`, history: chart('download', download) },
      { title: 'Elements', value: String(document.getElementsByTagName('*').length), detail: 'in the page', history: chart('elements', document.getElementsByTagName('*').length) },
      { title: 'Requests', value: String(all.length), detail: `${all.filter((e) => !e.transferSize && e.encodedBodySize).length} cached`, history: chart('requests', all.length) },
      { title: 'Files', value: 'by size', detail: '', lines: files.map((f) => `${cut(f.name, 12).padEnd(13)}${size(f.bytes).padStart(5)}`) },
    ],
  };
}

/** Measures once a second until the popover closes: frames drawn, and how late a 50 ms timer ran, which is how long the page was busy. */
function sampleStats() {
  if (stopSampling) return;
  let [frames, late, tick, seen] = [0, 0, performance.now(), downloaded()];
  let raf = requestAnimationFrame(function frame() {
    frames++;
    raf = requestAnimationFrame(frame);
  });
  const timer = setInterval(() => {
    const now = performance.now();
    late += Math.max(0, now - tick - 50);
    tick = now;
  }, 50);
  const second = setInterval(() => {
    const now = downloaded();
    tiles = sample(frames, Math.min(100, late / 10), now - seen);
    [frames, late, seen] = [0, 0, now];
    drawTiles();
  }, 1000);
  stopSampling = () => {
    cancelAnimationFrame(raf);
    clearInterval(timer);
    clearInterval(second);
    [tiles, stopSampling] = [null, null];
    charts.clear();
  };
}

function drawTiles() {
  const shown = tiles?.[statsTab];
  const bars = (t: Tile) => {
    const top = t.max || Math.max(...t.history!) * 1.25 || 1;
    return t.history!.map((v) => `<i style="height:${Math.min(100, (v / top) * 100)}%"></i>`).join('');
  };
  $('.tiles', statsPop)!.innerHTML =
    (shown
      ? shown
          .map(
            (t) =>
              `<div class="tile"><b>${esc(t.title)}</b><p><strong>${esc(t.value)}</strong><span>${esc(t.detail)}</span></p>${t.lines ? `<pre>${esc(t.lines.join('\n'))}</pre>` : `<div class="bars">${bars(t)}</div>`}</div>`,
          )
          .join('')
      : '<p class="wait">Measuring...</p>') + `<p class="note">${esc(NOTES[statsTab] ?? '')}</p>`;
}

/** Shows Stats' `tab`: Repo's rows, or charts. */
function statsTo(tab: string) {
  statsTab = tab;
  for (const b of $$('[data-stab]', statsPop)) {
    b.classList.toggle('on', b.dataset.stab === tab);
    b.setAttribute('aria-selected', String(b.dataset.stab === tab));
  }
  const charted = tab !== 'Repo';
  statsPop.classList.toggle('charts', charted);
  if (charted) sampleStats(), drawTiles();
  if (opener) place(statsPop, opener);
  (charted ? $('[data-stab].on', statsPop) : shownRows()[0])?.focus();
}
/** The tab before or after, as ←/→ move in kalipso-cli, stopping at the ends. */
function stepStats(by: number) {
  const tabs = $$('[data-stab]', statsPop).map((b) => b.dataset.stab!);
  statsTo(tabs[Math.max(0, Math.min(tabs.length - 1, tabs.indexOf(statsTab) + by))]);
}
statsPop.addEventListener('click', (e) => {
  const tab = (e.target as Element).closest<HTMLElement>('[data-stab]');
  if (tab) statsTo(tab.dataset.stab!);
});

// ---- Search (Ctrl+P) and commands (F1) ----

type Item = { label: string; hint?: string; detail?: string; run: () => void };
type Entry = { p: string; h: string; u: string; x: string };
const pal = $('#palette')!;
const palInput = $<HTMLInputElement>('#pal-input')!;
const palList = $('#pal-list')!;
let items: Item[] = [];
let sel = 0;
let mode: 'find' | 'pages' | 'commands' = 'find';
const MODES = { find: ['Search', 'Search the docs and tutorials'], pages: ['Find', 'Find a page by name'], commands: ['Commands', 'Type a command'] };
let before: HTMLElement | null = null;
let entries: Promise<Entry[]> | undefined;
const searchIndex = () => (entries ??= fetch(`${ROOT}search.json`).then((r) => r.json() as Promise<Entry[]>).catch(() => []));
/** Extra commands from the docs' panes. */
const actions: Item[] = [];

function mark(text: string, words: string[]) {
  const re = new RegExp(`(${words.map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('|')})`, 'gi');
  return text.split(re).map((part, i) => (i % 2 ? `<mark>${esc(part)}</mark>` : esc(part))).join('');
}

/** Sections that hold every word, best first: a word in the heading counts most. */
async function find(q: string, room = 140): Promise<(Item & { e: Entry })[]> {
  const all = await searchIndex();
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length)
    return all.filter((e) => !e.u.includes('#')).map((e) => ({ e, label: esc(e.p), hint: e.u || 'home', run: () => go(e.u) }));
  return all
    .map((e) => {
      const [h, p, x] = [e.h, e.p, e.x].map((s) => s.toLowerCase());
      let score = 0;
      for (const w of words) {
        if (!h.includes(w) && !p.includes(w) && !x.includes(w)) return null;
        score += (h.includes(w) ? 10 : 0) + (h.startsWith(w) ? 4 : 0) + (p.includes(w) ? 3 : 0) + Math.min(x.split(w).length - 1, 6);
      }
      return { e, score };
    })
    .filter((r) => r !== null)
    .sort((a, b) => b.score - a.score)
    .slice(0, 40)
    .map(({ e }) => {
      const at = Math.max(0, e.x.toLowerCase().indexOf(words[0]) - room / 4);
      const snippet = (at ? '…' : '') + e.x.slice(at, at + room);
      return { e, label: mark(e.h, words), hint: e.p, detail: mark(snippet, words), run: () => go(e.u) };
    });
}

function commands(): Item[] {
  const cmd = (label: string, run: () => void, hint = ''): Item => ({ label: esc(label), hint, run });
  const pages = $$<HTMLAnchorElement>('.tree a').map((a) => cmd(`Open ${a.textContent}`, () => a.click(), a.dataset.title));
  if (!pages.length)
    for (const [url, title] of [['', 'Home'], ['docs/', 'Docs'], ['tutorials/', 'Tutorials'], ['install/', 'Install']])
      pages.push(cmd(`Go to ${title}`, () => go(url)));
  return [
    cmd('Search the docs', () => openPalette('find'), 'Ctrl+P'),
    cmd('Find a page by name', () => openPalette('pages')),
    ...actions,
    ...pages,
    ...themeRows.map((r) => cmd(`Theme: ${r.dataset.theme}`, () => paint({ ...names, theme: r.dataset.theme! }, true))),
    ...accentRows.map((r) => cmd($('span', r)!.textContent!, () => paint({ ...names, accent: r.dataset.accent! }, true))),
    ...[['changelog/', 'Changelog'], ['docs/faq/', 'FAQ'], ['compare/', 'Compare'], ['license/', 'License'], ['privacy/', 'Privacy'], ['security/', 'Security']].map(([url, title]) =>
      cmd(`Go to ${title}`, () => go(url)),
    ),
    cmd('Copy the install command', () => $<HTMLButtonElement>('.installer .cmd:not([hidden]) .copy')?.click() ?? go('install/')),
    cmd('Open Kalipso on GitHub', () => (location.href = `https://github.com/${REPO}`)),
  ];
}

async function openPalette(m: typeof mode) {
  closePop();
  mode = m;
  before = document.activeElement as HTMLElement | null;
  pal.hidden = false;
  palInput.value = '';
  [$('#pal-title')!.textContent, palInput.placeholder] = MODES[m];
  palInput.focus();
  await fill();
}
function closePalette() {
  pal.hidden = true;
  before?.focus({ preventScroll: true });
}
async function fill() {
  const q = palInput.value.trim();
  items =
    mode === 'find'
      ? await find(q)
      : mode === 'pages'
        ? (await find('')).filter((i) => fuzzy(q, `${i.e.p} ${i.e.u}`))
        : commands().filter((i) => fuzzy(q, i.label));
  sel = 0;
  draw();
}
function draw() {
  palList.innerHTML =
    items
      .slice(0, 60)
      .map((it, i) => `<li role="option" id="pi${i}" data-i="${i}" aria-selected="${i === sel}"><span>${it.label}<em>${esc(it.hint ?? '')}</em></span>${it.detail ? `<small>${it.detail}</small>` : ''}</li>`)
      .join('') || '<li class="none">Nothing found. Fewer words find more.</li>';
  palInput.setAttribute('aria-activedescendant', `pi${sel}`);
  $(`#pi${sel}`)?.scrollIntoView({ block: 'nearest' });
}
function runItem(i: number) {
  const it = items[i];
  if (!it) return;
  closePalette();
  it.run();
}
palInput.addEventListener('input', fill);
palInput.addEventListener('keydown', (e) => {
  const step = { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8 }[e.key];
  if (step) {
    e.preventDefault();
    sel = Math.max(0, Math.min(Math.min(items.length, 60) - 1, sel + step));
    draw();
  } else if (e.key === 'Enter') {
    e.preventDefault();
    runItem(sel);
  }
});
palList.addEventListener('click', (e) => runItem(Number((e.target as Element).closest<HTMLElement>('[data-i]')?.dataset.i ?? -1)));
pal.addEventListener('click', (e) => e.target === pal && closePalette());

// ---- Copy buttons, and the installer's OS ----

for (const box of $$('.code')) {
  const b = document.createElement('button');
  b.className = 'copy';
  b.type = 'button';
  b.textContent = 'copy';
  b.addEventListener('click', async () => {
    const code = $('code', box)!;
    const text = [...code.childNodes].filter((n) => !(n instanceof Element && n.classList.contains('ps'))).map((n) => n.textContent).join('').trim();
    try {
      await navigator.clipboard.writeText(text);
      b.textContent = 'copied ✓';
    } catch {
      getSelection()?.selectAllChildren(code);
      b.textContent = 'Ctrl+C to copy';
    }
    setTimeout(() => (b.textContent = 'copy'), 1800);
  });
  box.append(b);
}

const platform = (navigator as Navigator & { userAgentData?: { platform: string } }).userAgentData?.platform || navigator.userAgent;
const OS = /win/i.test(platform) ? 'windows' : /mac|iphone|ipad/i.test(platform) ? 'macos' : 'linux';
const OS_NAME: Record<string, string> = { linux: 'Linux', macos: 'macOS', windows: 'Windows' };
const guess = $('#os-guess');
function pickOs(os: string) {
  for (const el of $$('.installer [data-os]')) {
    if (el instanceof HTMLButtonElement) el.setAttribute('aria-selected', String(el.dataset.os === os));
    else el.hidden = el.dataset.os !== os;
  }
  // Only while it's true: a visitor on Linux who picked CLI only isn't looking at Linux's line.
  if (guess)
    guess.textContent = `${os === OS ? `Looks like you’re on ${OS_NAME[OS]}. ` : ''}One line, then Kalipso keeps itself up to date.`;
}
pickOs(store.get('os', OS));

// ---- GitHub: the latest release and the repository's numbers ----

type Release = { tag_name: string; published_at: string; html_url: string; assets: { name: string; size: number; browser_download_url: string }[] };
/** A GitHub API answer, kept for 15 minutes across tabs: anonymous visitors get 60 requests an hour. */
function github<T>(path: string): Promise<T> {
  const key = `kalipso.gh${path}`;
  try {
    const hit = JSON.parse(localStorage.getItem(key) ?? 'null');
    if (hit && Date.now() - hit.t < 15 * 60_000) return Promise.resolve(hit.v as T);
  } catch {}
  return fetch(`https://api.github.com/repos/${REPO}${path}`, { headers: { Accept: 'application/vnd.github+json' } })
    .then((r) => (r.ok ? (r.json() as Promise<T>) : Promise.reject(new Error(`GitHub said ${r.status}`))))
    .then((v) => {
      try {
        localStorage.setItem(key, JSON.stringify({ t: Date.now(), v }));
      } catch {}
      return v;
    });
}
const release = github<Release>('/releases/latest');
const ticker = $('#ticker')!;
const tick = (pairs: [string, string][]) => (ticker.innerHTML = pairs.map(([k, v]) => `<span>${k} <b>${esc(v)}</b></span>`).join(''));
const always: [string, string][] = [['AGENTS', '12'], ['LANGUAGES', '180+'], ['THEMES', String(themeRows.length)], ['LICENSE', 'MIT'], ['BUILT WITH', 'Rust · Ratatui · WezTerm']];
tick(always);
release.then(
  (rel) => {
    tick([['LATEST', `${rel.tag_name} · ${ago(rel.published_at)}`], ...always]);
    $('#ver')!.textContent = rel.tag_name;
  },
  () => {},
);

const assets = $('#assets');
if (assets)
  release
    .then((rel) => {
      const size = (n: number) => (n > 1e6 ? `${(n / 1e6).toFixed(1)} MB` : `${Math.round(n / 1e3)} kB`);
      const osOf = (name: string) => (name.includes('windows') ? 'windows' : name.includes('macos') ? 'macos' : 'linux');
      assets.innerHTML =
        `<p class="muted">${esc(rel.tag_name)}, published ${ago(rel.published_at)}. <a href="${esc(rel.html_url)}">Release notes ↗</a></p>` +
        rel.assets
          .filter((a) => !a.name.endsWith('.sha256'))
          .sort((a, b) => Number(osOf(b.name) === OS) - Number(osOf(a.name) === OS))
          .map((a) => {
            const url = esc(a.browser_download_url);
            const what = a.name.startsWith('kalipso-cli') ? 'kalipso-cli' : 'Kalipso';
            return `<div class="asset${osOf(a.name) === OS ? ' mine' : ''}"><b>${what} for ${OS_NAME[osOf(a.name)]}</b><a href="${url}">${esc(a.name)}</a><small>${size(a.size)} · <a href="${url}.sha256">sha256</a></small></div>`;
          })
          .join('');
    })
    .catch(() => {
      assets.innerHTML = `<p class="muted">GitHub didn’t answer. <a href="https://github.com/${REPO}/releases/latest">The latest release is here ↗</a></p>`;
    });

// ---- The changelog ----

type Notes = Release & { body: string };
const releases = $('#releases');
/** A line of GitHub's generated notes: "* feat(scope): text by @someone in https://…/pull/12". */
const NOTE = /^[*-] (\w+)(?:\(([^)]*)\))?!?: (.+?)(?: by @[\w-]+)?(?: in https:\/\/github\.com\/[\w.-]+\/[\w.-]+\/pull\/(\d+))?$/;
if (releases)
  github<Notes[]>('/releases?per_page=30')
    .then((list) => {
      releases.innerHTML = list
        .map((rel) => {
          const items = (rel.body ?? '')
            .split('\n')
            .map((line) => line.trim().match(NOTE))
            .filter((m): m is RegExpMatchArray => !!m && !(m[1] === 'chore' && m[2] === 'release'))
            .map(([, type, scope, text, pr]) =>
              `<li><b class="t t-${esc(type)}">${esc(type)}</b>${scope ? `<i>${esc(scope)}</i>` : ''}<span>${esc(text).replace(/`([^`]+)`/g, '<code>$1</code>')}</span>` +
              (pr ? ` <a href="https://github.com/${REPO}/pull/${pr}">#${pr}</a>` : '') + '</li>',
            )
            .join('');
          const date = new Date(rel.published_at).toLocaleDateString('en', { year: 'numeric', month: 'short', day: 'numeric' });
          return `<li class="rel"><header><a class="tag" href="${esc(rel.html_url)}">${esc(rel.tag_name)}</a><time datetime="${esc(rel.published_at)}">${date} · ${ago(rel.published_at)}</time></header>` +
            (items ? `<ul>${items}</ul>` : `<p class="muted"><a href="${esc(rel.html_url)}">Release notes ↗</a></p>`) + '</li>';
        })
        .join('');
    })
    .catch(() => {
      releases.innerHTML = `<li class="muted">GitHub didn’t answer. <a href="https://github.com/${REPO}/releases">Every release is on GitHub ↗</a></li>`;
    });

// ---- Cards that rise into view, and start their icons' motion ----

const rise = new IntersectionObserver(
  (seen) => {
    for (const e of seen)
      if (e.isIntersecting) {
        e.target.classList.add('in');
        rise.unobserve(e.target);
      }
  },
  { rootMargin: '0px 0px -6% 0px' },
);
for (const el of $$('[data-reveal]')) rise.observe(el);

// ---- Docs: the three panes ----

const ide = $('.ide');
const out = $('#out');
const sh = $<HTMLInputElement>('#sh');
let focusPane = (_n: number) => {};
let walkTabs = (_delta: number) => {};
let pickTab = (_i: number) => {};
let showTerm = (_show?: boolean) => {};
let toggleFiles = () => {};
let zoom = () => {};
let setLayout = (_row: HTMLElement) => {};
let focused = 2;

if (ide) {
  const panes = $$('.pane', ide);
  const narrow = matchMedia('(max-width: 820px)');
  const medium = matchMedia('(max-width: 1180px)');
  const visible = (p: HTMLElement) => p.offsetParent !== null || getComputedStyle(p).position === 'fixed';

  focusPane = (n) => {
    if (n === 1 && !visible(panes[0])) toggleFiles();
    if (n === 3 && !visible(panes[2])) showTerm(true);
    setFocus(n);
    (n === 3 ? sh : $('.pbody', panes[n - 1]))?.focus({ preventScroll: true });
  };
  const setFocus = (n: number) => {
    focused = n;
    for (const p of panes) p.classList.toggle('on', p.dataset.pane === String(n));
  };
  ide.addEventListener('focusin', (e) => {
    const p = (e.target as Element).closest<HTMLElement>('.pane');
    if (p) setFocus(Number(p.dataset.pane));
  });
  ide.addEventListener('pointerdown', (e) => {
    const p = (e.target as Element).closest<HTMLElement>('.pane');
    if (p) setFocus(Number(p.dataset.pane));
  });

  toggleFiles = () => {
    if (narrow.matches) ide.classList.toggle('show-files');
    else store.set('files', !ide.classList.toggle('no-files'));
    if (!visible(panes[0]) && focused === 1) focusPane(2);
  };
  showTerm = (show) => {
    const cls = medium.matches ? 'show-term' : 'no-term';
    const now = visible(panes[2]);
    const want = show ?? !now;
    ide.classList.toggle(cls, medium.matches ? want : !want);
    if (!medium.matches) store.set('term', want);
    if (want) setFocus(3), sh?.focus({ preventScroll: true });
    else if (focused === 3) focusPane(2);
  };
  zoom = () => {
    if (ide.dataset.zoom) {
      delete ide.dataset.zoom;
      for (const p of panes) p.classList.remove('zoomed');
    } else {
      ide.dataset.zoom = String(focused);
      panes[focused - 1].classList.add('zoomed');
    }
  };
  if (!store.get('files', true)) ide.classList.add('no-files');
  if (!store.get('term', true)) ide.classList.add('no-term');
  // A tree link on a phone closes the drawer it's in.
  $('.tree')?.addEventListener('click', () => ide.classList.remove('show-files'));

  // Files | Outline
  const fileTab = (name: string) => {
    for (const el of $$('.files [data-tab]')) {
      if (el instanceof HTMLButtonElement) el.classList.toggle('on', el.dataset.tab === name);
      else el.hidden = el.dataset.tab !== name;
    }
    store.set('filetab', name);
  };
  fileTab(store.get('filetab', 'tree'));
  $('.files .ptabs')!.addEventListener('click', (e) => {
    const t = (e.target as HTMLElement).closest<HTMLElement>('[data-tab]');
    if (t) fileTab(t.dataset.tab!);
  });
  actions.push(
    { label: 'Next tab, on into the next pane', hint: 'Alt+→', run: () => walkTabs(1) },
    { label: 'Previous tab, back into the previous pane', hint: 'Alt+←', run: () => walkTabs(-1) },
    { label: 'Zoom the focused pane', hint: 'Alt+Z', run: () => zoom() },
    { label: 'Hide / show the Explorer', hint: 'Ctrl+B', run: () => toggleFiles() },
    { label: 'Hide / show the Terminal', run: () => showTerm() },
    { label: 'Show this page’s outline', run: () => (fileTab('outline'), focusPane(1)) },
    { label: 'Reset the pane sizes', run: () => resetWidths() },
  );

  // Open pages become editor tabs, as files do in kalipso-cli.
  type Tab = { url: string; file: string; title: string };
  const etabs = $('.etabs')!;
  const here: Tab = { url: etabs.dataset.url!, file: etabs.dataset.file!, title: etabs.dataset.title! };
  let open = store.get<Tab[]>('tabs', []);
  if (!open.some((t) => t.url === here.url)) open.push(here);
  open = open.slice(-6);
  if (!open.some((t) => t.url === here.url)) open[0] = here;
  store.set('tabs', open);
  etabs.innerHTML = open
    .map((t) => `<span class="etab${t.url === here.url ? ' on' : ''}"><a href="${ROOT}${t.url}" title="${esc(t.title)}">${esc(t.file)}</a><button data-close="${esc(t.url)}" aria-label="Close ${esc(t.file)}">×</button></span>`)
    .join('');
  etabs.addEventListener('click', (e) => {
    const url = (e.target as HTMLElement).closest<HTMLElement>('[data-close]')?.dataset.close;
    if (url === undefined) return;
    const i = open.findIndex((t) => t.url === url);
    open.splice(i, 1);
    store.set('tabs', open);
    if (url === here.url) go((open[Math.min(i, open.length - 1)] ?? { url: 'docs/' }).url);
    else (e.target as HTMLElement).closest('.etab')!.remove();
  });

  // As in kalipso-cli: Alt+←/→ walk every tab in a row, the Explorer's then the editor's then the
  // terminal's, and round; Alt+1…9 picks one in the focused pane. An editor tab is a page.
  const FILE_TABS = ['tree', 'outline'];
  const showTab = (pane: number, i: number) => {
    if (pane === 1 && i < FILE_TABS.length) fileTab(FILE_TABS[i]), focusPane(1);
    else if (pane === 2 && i < open.length) open[i].url === here.url ? focusPane(2) : go(open[i].url);
    else if (pane === 3 && i === 0) focusPane(3);
  };
  walkTabs = (delta) => {
    const stops = [...FILE_TABS.map((_, i) => [1, i]), ...open.map((_, i) => [2, i]), [3, 0]];
    const at = [0, FILE_TABS.indexOf(store.get('filetab', 'tree')), open.findIndex((t) => t.url === here.url), 0][focused];
    const now = Math.max(0, stops.findIndex(([p, i]) => p === focused && i === at));
    const [pane, i] = stops[(now + delta + stops.length) % stops.length];
    showTab(pane, i);
  };
  pickTab = (i) => showTab(focused, i);

  // Drag a border to resize; double-click it to reset. Kept between visits, as kalipso-cli does.
  const widths = store.get<{ w1?: number; w3?: number; layout?: string }>('panes', {});
  const setWidth = (k: 'w1' | 'w3', px: number) => {
    widths[k] = Math.round(Math.min(Math.max(px, 170), innerWidth * 0.45));
    ide.style.setProperty(`--${k}`, `${widths[k]}px`);
  };
  const resetWidths = () => {
    delete widths.w1;
    delete widths.w3;
    delete widths.layout;
    ide.style.removeProperty('--w1');
    ide.style.removeProperty('--w3');
    store.set('panes', widths);
  };
  if (widths.w1) setWidth('w1', widths.w1);
  if (widths.w3) setWidth('w3', widths.w3);
  for (const g of $$('.gutter', ide)) {
    g.addEventListener('pointerdown', (e) => {
      g.setPointerCapture(e.pointerId);
      const box = ide.getBoundingClientRect();
      const move = (ev: PointerEvent) => (g.dataset.resize === '1' ? setWidth('w1', ev.clientX - box.left - 14) : setWidth('w3', box.right - ev.clientX - 14));
      delete widths.layout;
      g.addEventListener('pointermove', move);
      g.addEventListener('pointerup', () => (g.removeEventListener('pointermove', move), store.set('panes', widths)), { once: true });
    });
    g.addEventListener('dblclick', resetWidths);
  }

  // The Layout popover's arrangements, from kalipso-cli's: the Explorer and Terminal panes' shares of
  // the width, 0 for hidden. Each also shows the Terminal pane and ends a zoom.
  setLayout = (row) => {
    const [files, term] = [Number(row.dataset.files), Number(row.dataset.term)];
    if (ide.dataset.zoom) zoom();
    if (files > 0 !== visible(panes[0])) toggleFiles();
    if (!visible(panes[2])) showTerm(true);
    if (row.dataset.layout === '0') resetWidths();
    else {
      const width = ide.clientWidth;
      if (files > 0) setWidth('w1', files * width);
      setWidth('w3', term * width);
      widths.layout = row.dataset.layout;
      store.set('panes', widths);
    }
  };
  isSet = (what, row) =>
    what === 'files' ? (narrow.matches ? ide.classList.contains('show-files') : !ide.classList.contains('no-files'))
    : what === 'term' ? (medium.matches ? ide.classList.contains('show-term') : !ide.classList.contains('no-term'))
    : what === 'zoom' ? Boolean(ide.dataset.zoom)
    : !ide.dataset.zoom && (widths.layout ?? (widths.w1 || widths.w3 ? '' : '0')) === row.dataset.layout;

  // The outline follows the reading.
  const links = new Map($$<HTMLAnchorElement>('.outline a').map((a) => [decodeURIComponent(a.hash.slice(1)), a]));
  const spy = new IntersectionObserver(
    (seen) => {
      const top = seen.find((s) => s.isIntersecting);
      if (!top) return;
      for (const a of links.values()) a.classList.remove('on');
      links.get(top.target.id)?.classList.add('on');
    },
    { root: narrow.matches ? null : $('.editor .pbody'), rootMargin: '0px 0px -75% 0px' },
  );
  for (const id of links.keys()) {
    const h = document.getElementById(id);
    if (h) spy.observe(h);
  }
}

// ---- The docs shell ----

if (out && sh) {
  const history = store.get<string[]>('history', []);
  let back = history.length;
  const print = (html: string, cls = '') => {
    const d = document.createElement('div');
    if (cls) d.className = cls;
    d.innerHTML = html;
    out.append(d);
    out.parentElement!.scrollTop = out.parentElement!.scrollHeight;
  };
  const pages = () => $$<HTMLAnchorElement>('.tree a');
  const page = (q: string) =>
    pages().find((a) => a.textContent!.replace(/^\d+-/, '').startsWith(q)) ?? pages().find((a) => fuzzy(q, a.textContent!));
  const command = (os: string) => $(`.installer [data-os="${os}"] code`)?.textContent ?? '';
  const EGGS: Record<string, string> = {
    sudo: 'Nice try. kalipso-cli never needs root.',
    vim: 'Vim mode isn’t built yet. It’s on the list in docs/cli.md, under “Not built yet”.',
    emacs: 'M-x patience. Not built yet either.',
    claude: 'Claude Code runs in the real thing: type <b>install</b> for the one-liner, then Alt+← in Kalipso.',
    rm: 'Not on my island.',
  };
  const COMMANDS: Record<string, [string, (args: string[]) => void | Promise<void>]> = {
    help: ['list these commands', () => print(Object.entries(COMMANDS).map(([k, [d]]) => `<b>${k.padEnd(9)}</b><small>${d}</small>`).join('\n'))],
    ls: ['list the pages', () => print(pages().map((a) => `<a href="${a.href}">${esc(a.textContent!)}</a>`).join('\n'))],
    open: [
      'open a page: open cli',
      ([q = '']) => {
        const a = q && page(q);
        if (!a) return print(`open: no page like ‘${esc(q)}’. Try <b>ls</b>.`, 'err');
        print(`<small>opening ${esc(a.textContent!)}…</small>`);
        location.href = a.href;
      },
    ],
    grep: [
      'search everything: grep tmux',
      async (words) => {
        if (!words.length) return print('grep: what should I look for?', 'err');
        const hits = await find(words.join(' '), 60);
        if (!hits.length) return print(`<small>no match for ‘${esc(words.join(' '))}’</small>`);
        print(
          hits
            .slice(0, 6)
            .map((h) => `<a href="${ROOT}${h.e.u}">${esc(h.e.p)} › ${h.label}</a>\n  <small>${h.detail}</small>`)
            .join('\n') + (hits.length > 6 ? `\n<small>…and ${hits.length - 6} more. Ctrl+P shows them all.</small>` : ''),
        );
      },
    ],
    theme: [
      'list or set a theme: theme netrunner',
      (words) => {
        const q = words.join(' ').toLowerCase();
        if (!q) return print(themeRows.map((r) => `${r.dataset.theme === names.theme ? '<b>✓</b>' : ' '} ${esc(r.dataset.theme!)}`).join('\n'));
        const row = themeRows.find((r) => r.dataset.theme!.toLowerCase().includes(q)) ?? themeRows.find((r) => fuzzy(q, r.dataset.theme!));
        if (!row) return print(`theme: no theme like ‘${esc(q)}’`, 'err');
        paint({ ...names, theme: row.dataset.theme! }, true);
        print(`<small>theme set to</small> ${esc(row.dataset.theme!)}`);
      },
    ],
    install: [
      'the install command: install windows',
      ([os = store.get('os', OS)]) => {
        const key = Object.keys(OS_NAME).find((k) => k.startsWith(os.toLowerCase())) ?? (os === 'cli' ? 'cli' : '');
        if (!key) return print('install: linux, macos, windows or cli', 'err');
        print(`<small># ${key === 'cli' ? 'kalipso-cli only' : OS_NAME[key]}</small>\n${esc(command(key) || 'see the install page')}`);
      },
    ],
    version: [
      'this site, and the latest release',
      async () => {
        print(`<small>docs built from</small> v${VERSION}`);
        await release.then(
          (r) => print(`<small>latest release</small>  ${esc(r.tag_name)}, ${ago(r.published_at)}`),
          () => print('<small>GitHub didn’t answer</small>'),
        );
      },
    ],
    agents: [
      'what Alt+T can run',
      async () => {
        const list: { key: string; label: string; program: string }[] = await fetch(`${ROOT}agents.json`).then((r) => r.json(), () => []);
        print(list.map((a) => `<b>${a.key}</b>  ${esc(a.label.padEnd(16))}<small>${esc(a.program)}</small>`).join('\n'));
      },
    ],
    keys: ['the keys this site shares with kalipso-cli', () => print($$('#pop-keys .row').map((r) => `<b>${esc(($('em', r)?.textContent ?? '').padEnd(16))}</b><small>${esc($('span', r)?.textContent ?? '')}</small>`).join('\n'))],
    clear: ['clear the screen (Ctrl+L)', () => out.replaceChildren()],
    exit: ['close this pane', () => showTerm(false)],
  };
  const run = async (line: string) => {
    print(`<span class="ps1">~/docs <b>❯</b></span> ${esc(line)}`, 'cmd');
    const [name = '', ...args] = line.trim().split(/\s+/);
    if (!name) return;
    if (COMMANDS[name]) await COMMANDS[name][1](args);
    else if (name in EGGS) print(EGGS[name]);
    else print(`zsh: command not found: ${esc(name)}. Type <b>help</b>.`, 'err');
  };
  print(`<small>Kalipso docs shell, v${VERSION}. Type</small> help<small>, or try</small> grep alt<small>.</small>`);
  sh.addEventListener('keydown', async (e) => {
    if (e.key === 'Enter') {
      const line = sh.value;
      sh.value = '';
      if (line.trim()) {
        history.push(line);
        store.set('history', history.slice(-50));
      }
      back = history.length;
      await run(line);
    } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault();
      back = Math.max(0, Math.min(history.length, back + (e.key === 'ArrowUp' ? -1 : 1)));
      sh.value = history[back] ?? '';
    } else if (e.key === 'Tab') {
      e.preventDefault();
      const [name, arg] = sh.value.split(/\s+/);
      if (arg === undefined) {
        const match = Object.keys(COMMANDS).filter((k) => k.startsWith(name));
        if (match.length === 1) sh.value = `${match[0]} `;
        else if (match.length) print(match.join('  '), 'dim');
      } else if (name === 'open') {
        const match = pages().map((a) => a.textContent!.replace(/\.md$/, '')).filter((p) => p.startsWith(arg));
        if (match.length === 1) sh.value = `open ${match[0]}`;
        else if (match.length) print(match.join('  '), 'dim');
      }
    } else if (e.key === 'l' && e.ctrlKey) {
      e.preventDefault();
      out.replaceChildren();
    }
  });
  $('.shell')!.addEventListener('click', (e) => !(e.target as Element).closest('a') && !getSelection()?.toString() && sh.focus());
}

// ---- Tutorial videos: a chapter plays from where it starts, and the one playing is marked ----

const video = $<HTMLVideoElement>('.video video');
if (video) {
  const chapters = $$('.chapters [data-t]');
  document.addEventListener('click', (e) => {
    const at = (e.target as Element).closest<HTMLElement>('[data-t]');
    if (!at) return;
    video.currentTime = Number(at.dataset.t);
    void video.play();
    video.scrollIntoView({ block: 'nearest', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
  });
  video.addEventListener('timeupdate', () => {
    const now = chapters.filter((c) => Number(c.dataset.t) <= video.currentTime + 0.3).at(-1);
    for (const c of chapters) c.classList.toggle('on', c === now);
  });
}

// ---- Clicks and keys ----

/** What a footer button or a popover row runs. */
const CMDS: Record<string, () => void> = {
  find: () => openPalette('find'),
  pages: () => openPalette('pages'),
  palette: () => openPalette('commands'),
  term: () => showTerm(),
  files: () => toggleFiles(),
  zoom: () => zoom(),
  wide: () => (focusPane(2), zoom()),
  next: () => walkTabs(1),
  prev: () => walkTabs(-1),
};

document.addEventListener('click', (e) => {
  const el = (e.target as Element).closest<HTMLElement>('[data-theme],[data-accent],[data-cmd],[data-pop],[data-os],[data-go],[data-layout]');
  if (openPop && !(e.target as Element).closest('.pop,[data-pop]')) closePop(false);
  if (!el) return;
  if (el.dataset.pop) togglePop(el);
  else if (el.dataset.theme || el.dataset.accent) paint(pick(el), true);
  else if (el.dataset.os && el instanceof HTMLButtonElement) {
    pickOs(el.dataset.os);
    store.set('os', el.dataset.os);
  } else if (el.dataset.check) {
    // A setting: the popover stays open on it, with its ✓ moved.
    el.dataset.layout ? setLayout(el) : CMDS[el.dataset.cmd!]?.();
    check();
    el.focus();
  } else {
    closePop(false);
    if (el.dataset.go) location.href = el.dataset.go;
    else CMDS[el.dataset.cmd!]?.();
  }
});

document.addEventListener('keydown', (e) => {
  const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement;
  if (e.key === 'Escape') {
    if (!pal.hidden) closePalette();
    else if (openPop) closePop();
    else if (ide?.dataset.zoom) zoom();
    else ide?.classList.remove('show-files', 'show-term');
    return;
  }
  if (openPop) {
    const rows = shownRows();
    const i = rows.indexOf(document.activeElement as HTMLButtonElement);
    const step = { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8 }[e.key];
    if (openPop === statsPop && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) stepStats(e.key === 'ArrowRight' ? 1 : -1);
    else if (step) rows[i < 0 ? 0 : Math.abs(step) > 1 ? Math.max(0, Math.min(rows.length - 1, i + step)) : (i + step + rows.length) % rows.length]?.focus();
    else if (e.key === 'Home' || e.key === 'End') rows.at(e.key === 'Home' ? 0 : -1)?.focus();
    else if (e.key === 'Backspace') setFilter(filter.slice(0, -1));
    // A space picks the row, as on any button, until there's a filter to add it to.
    else if (e.key.length === 1 && (e.key !== ' ' || filter) && !e.ctrlKey && !e.metaKey && !e.altKey) setFilter(filter + e.key);
    else return;
    e.preventDefault();
    return;
  }
  if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.code === 'KeyP') {
    e.preventDefault();
    openPalette('find');
  } else if (e.key === 'F1') {
    e.preventDefault();
    openPalette('commands');
  } else if (e.key === '/' && !typing && pal.hidden) {
    e.preventDefault();
    openPalette('find');
  } else if (ide && e.ctrlKey && !e.shiftKey && !e.altKey && e.code === 'KeyB') {
    e.preventDefault();
    toggleFiles();
  } else if (ide && e.altKey && !e.ctrlKey && !e.metaKey) {
    const digit = /^Digit([1-9])$/.exec(e.code);
    const keys: Record<string, () => void> = {
      ArrowLeft: () => walkTabs(-1),
      ArrowRight: () => walkTabs(1),
      KeyZ: zoom,
      PageUp: () => $<HTMLAnchorElement>('.pager .prev')?.click(),
      PageDown: () => $<HTMLAnchorElement>('.pager .next')?.click(),
    };
    const act = digit ? () => pickTab(Number(digit[1]) - 1) : e.shiftKey ? undefined : keys[e.code];
    if (act) {
      e.preventDefault();
      act();
    }
  } else if (ide && focused === 1 && e.shiftKey && !typing && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
    $$<HTMLButtonElement>('.files .ptabs button:not(.on)')[0]?.click();
  }
});
