// What every page does: themes, popovers, search, copy buttons, the installer's OS, and on docs pages
// kalipso-cli's three panes with their keys and the docs shell. Plain DOM, no framework.
export {};

const $ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document) => root.querySelector<T>(sel);
const $$ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document) => [...root.querySelectorAll<T>(sel)];
const ROOT = document.body.dataset.root ?? '';
const VERSION = document.body.dataset.version ?? '';
const REPO = 'alexcolls/kalipso';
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

// ---- Themes: the ten of src/theme.rs, and an accent ----

type Names = { theme: string; accent: string };
const themeRows = $$('#pop-theme [data-theme]');
const accentRows = $$('#pop-theme [data-accent]');
let names: Names = store.get('names', { theme: themeRows[0]?.dataset.theme ?? '', accent: 'Cursor' });

function paint(n: Names, keep: boolean) {
  const t = (themeRows.find((r) => r.dataset.theme === n.theme) ?? themeRows[0]).dataset;
  const accent = accentRows.find((r) => r.dataset.accent === n.accent)?.dataset.color || t.cursor!;
  const vars = { bg: t.bg!, fg: t.fg!, accent, cursor: t.cursor! };
  for (const [k, v] of Object.entries(vars)) document.documentElement.style.setProperty(`--${k}`, v);
  $('meta[name=theme-color]')?.setAttribute('content', vars.bg);
  if (keep) {
    names = n;
    store.set('names', n);
    store.set('vars', vars);
  }
  for (const r of $$('[data-theme]')) r.classList.toggle('on', r.dataset.theme === names.theme);
  for (const r of accentRows) r.classList.toggle('on', r.dataset.accent === names.accent);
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

// ---- Footer popovers ----

let openPop: HTMLElement | null = null;
function togglePop(button: HTMLElement) {
  const pop = $(`#pop-${button.dataset.pop}`)!;
  const same = openPop === pop;
  closePop();
  if (same) return;
  pop.hidden = false;
  const r = button.getBoundingClientRect();
  pop.style.left = `${Math.max(8, Math.min(r.left, innerWidth - pop.offsetWidth - 8))}px`;
  button.setAttribute('aria-expanded', 'true');
  openPop = pop;
  $('.row.on', pop)?.scrollIntoView({ block: 'nearest' });
}
function closePop() {
  if (!openPop) return;
  openPop.hidden = true;
  openPop = null;
  for (const b of $$('[data-pop]')) b.setAttribute('aria-expanded', 'false');
  paint(names, false);
}

// ---- Search (Ctrl+P) and commands (F1) ----

type Item = { label: string; hint?: string; detail?: string; run: () => void };
type Entry = { p: string; h: string; u: string; x: string };
const pal = $('#palette')!;
const palInput = $<HTMLInputElement>('#pal-input')!;
const palList = $('#pal-list')!;
let items: Item[] = [];
let sel = 0;
let mode: 'find' | 'commands' = 'find';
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
    ...actions,
    ...pages,
    ...themeRows.map((r) => cmd(`Theme: ${r.dataset.theme}`, () => paint({ ...names, theme: r.dataset.theme! }, true))),
    ...accentRows.map((r) => cmd(`Accent: ${r.textContent!.replace('✓', '')}`, () => paint({ ...names, accent: r.dataset.accent! }, true))),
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
  $('#pal-title')!.textContent = m === 'find' ? 'Search' : 'Commands';
  palInput.placeholder = m === 'find' ? 'Search the docs and tutorials' : 'Type a command';
  palInput.focus();
  await fill();
}
function closePalette() {
  pal.hidden = true;
  before?.focus({ preventScroll: true });
}
async function fill() {
  const q = palInput.value.trim();
  items = mode === 'find' ? await find(q) : commands().filter((i) => fuzzy(q, i.label));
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
function pickOs(os: string) {
  for (const el of $$('.installer [data-os]')) {
    if (el instanceof HTMLButtonElement) el.setAttribute('aria-selected', String(el.dataset.os === os));
    else el.hidden = el.dataset.os !== os;
  }
}
pickOs(store.get('os', OS));
const guess = $('#os-guess');
if (guess) guess.textContent = `Looks like you’re on ${OS_NAME[OS]}. One line, then Kalipso keeps itself up to date.`;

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
const always: [string, string][] = [['AGENTS', '12'], ['LANGUAGES', '180+'], ['THEMES', '10'], ['LICENSE', 'MIT'], ['BUILT WITH', 'Rust · Ratatui · WezTerm']];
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
let focused = 2;

if (ide) {
  const panes = $$('.pane', ide);
  const PANES = ['', 'Files', 'Editor', 'Terminal'];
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
    $('.foot .mode')!.textContent = PANES[n];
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
    { label: 'Hide / show the Files pane', hint: 'Ctrl+B', run: () => toggleFiles() },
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

  // As in kalipso-cli: Alt+←/→ walk every tab in a row, Files' then the editor's then the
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
  const widths = store.get<{ w1?: number; w3?: number }>('panes', {});
  const setWidth = (k: 'w1' | 'w3', px: number) => {
    widths[k] = Math.round(Math.min(Math.max(px, 170), innerWidth * 0.45));
    ide.style.setProperty(`--${k}`, `${widths[k]}px`);
  };
  const resetWidths = () => {
    delete widths.w1;
    delete widths.w3;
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
      g.addEventListener('pointermove', move);
      g.addEventListener('pointerup', () => (g.removeEventListener('pointermove', move), store.set('panes', widths)), { once: true });
    });
    g.addEventListener('dblclick', resetWidths);
  }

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
    keys: ['the keys this site shares with kalipso-cli', () => print($$('#pop-keys .row').map((r) => `<b>${esc(($('.k', r)?.textContent ?? '').padEnd(16))}</b><small>${esc(r.lastChild?.textContent ?? '')}</small>`).join('\n'))],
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

// ---- Clicks and keys ----

document.addEventListener('click', (e) => {
  const el = (e.target as Element).closest<HTMLElement>('[data-theme],[data-accent],[data-cmd],[data-pop],[data-os]');
  if (openPop && !(e.target as Element).closest('.pop,[data-pop]')) closePop();
  if (!el) return;
  if (el.dataset.pop) togglePop(el);
  else if (el.dataset.theme || el.dataset.accent) paint(pick(el), true);
  else if (el.dataset.os && el instanceof HTMLButtonElement) {
    pickOs(el.dataset.os);
    store.set('os', el.dataset.os);
  } else if (el.dataset.cmd === 'find') openPalette('find');
  else if (el.dataset.cmd === 'palette') openPalette('commands');
  else if (el.dataset.cmd === 'term') showTerm();
  else if (el.dataset.cmd === 'files') toggleFiles();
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
  if (openPop && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
    e.preventDefault();
    const rows = $$<HTMLButtonElement>('button.row', openPop);
    const i = rows.indexOf(document.activeElement as HTMLButtonElement);
    rows[(i + (e.key === 'ArrowDown' ? 1 : -1) + rows.length) % rows.length]?.focus();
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
