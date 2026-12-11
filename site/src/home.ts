// The home page: an ASCII sea under the title, a replay of kalipso-cli at work, and the Alt+T menu.
export {};

const $ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document) => root.querySelector<T>(sel)!;
const $$ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document) => [...root.querySelectorAll<T>(sel)];
const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
const css = (name: string) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

/** a..b in sRGB, as a canvas color. */
function mix(a: string, b: string, t: number) {
  const rgb = (h: string) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
  const [x, y] = [rgb(a), rgb(b)];
  return `rgb(${x.map((v, i) => Math.round(v + (y[i] - v) * t)).join(' ')})`;
}

// ---- The sea ----

const hero = $('.hero');
const canvas = $<HTMLCanvasElement>('#sea');
const pen = canvas.getContext('2d')!;
const SIZE = 14;
let cols = 0;
let rows = 0;
let cw = 8;
let ch = 17;
let horizon = 0;
let ramp = [' ', '.', '·', '-', '~', '≈', '≋'];
let colors: string[] = [];
let stars: { x: number; y: number; phase: number }[] = [];
/** Cells kept clear so text over the sea stays readable, and cells kept starless. */
let clear = new Set<number>();
let starless = new Set<number>();
const ripples: { x: number; y: number; t: number }[] = [];

function paintColors() {
  const [bg, fg, accent] = [css('--bg'), css('--fg'), css('--accent')];
  colors = ramp.map((_, i) => (i < 4 ? mix(bg, fg, 0.12 + i * 0.12) : mix(fg, accent, (i - 3) / 3)));
  colors.push(mix(bg, fg, 0.3), mix(bg, fg, 0.7)); // dim and bright stars
}

function cells(el: Element, pad: number, into: Set<number>) {
  const range = document.createRange();
  range.selectNodeContents(el);
  const r = range.getBoundingClientRect();
  const h = hero.getBoundingClientRect();
  if (!r.width) return;
  for (let y = Math.floor((r.top - h.top) / ch) - pad; y <= Math.ceil((r.bottom - h.top) / ch) + pad - 1; y++)
    for (let x = Math.floor((r.left - h.left) / cw) - pad * 2; x <= Math.ceil((r.right - h.left) / cw) + pad * 2; x++) into.add(y * 10_000 + x);
}

function resize() {
  const dpr = Math.min(devicePixelRatio || 1, 2);
  const { clientWidth: w, clientHeight: h } = hero;
  canvas.width = w * dpr;
  canvas.height = h * dpr;
  pen.setTransform(dpr, 0, 0, dpr, 0, 0);
  // Not Fira Code: its ligatures would join "--" and "~~" into lines.
  pen.font = `${SIZE}px ui-monospace, "DejaVu Sans Mono", Menlo, Consolas, monospace`;
  pen.textBaseline = 'top';
  cw = pen.measureText('M').width;
  ch = Math.round(SIZE * 1.22);
  // Rows are drawn as strings, so every glyph must be one cell wide.
  if (ramp.some((c) => Math.abs(pen.measureText(c).width - cw) > 0.1)) ramp = [' ', '.', ',', '-', '~', '=', '*'];
  cols = Math.ceil(w / cw);
  rows = Math.ceil(h / ch);
  const title = $('.title').getBoundingClientRect();
  horizon = Math.floor((title.top - hero.getBoundingClientRect().top + title.height * 0.6) / ch);
  clear = new Set();
  starless = new Set();
  for (const el of $$('.boot, .lede, .sub, .epigraph')) cells(el, 1, clear);
  cells($('.title'), 1, starless);
  stars = Array.from({ length: Math.round(cols * horizon * 0.014) }, () => ({
    x: Math.floor(Math.random() * cols),
    y: Math.floor(Math.random() * Math.max(horizon - 1, 1)),
    phase: Math.random() * 7,
  })).filter((s) => !starless.has(s.y * 10_000 + s.x) && !clear.has(s.y * 10_000 + s.x));
  paintColors();
  draw(performance.now() / 1000);
}

function draw(t: number) {
  pen.clearRect(0, 0, canvas.width, canvas.height);
  const levels = ramp.length;
  while (ripples.length && t - ripples[0].t > 5) ripples.shift();
  // Stars: twinkling dots above the horizon.
  for (const s of stars) {
    const b = Math.sin(t * 1.3 + s.phase * 3);
    if (b < -0.6) continue;
    pen.fillStyle = colors[levels + (b > 0.6 ? 1 : 0)];
    pen.fillText(b > 0.92 ? '+' : s.phase > 5 ? '·' : '.', s.x * cw, s.y * ch);
  }
  // The sea: three swells in perspective, plus ripples where the pointer went.
  const line: string[][] = Array.from({ length: levels }, () => []);
  for (let r = Math.max(horizon, 0); r < rows; r++) {
    const d = (r - horizon + 1) / (rows - horizon + 1); // 0 at the horizon, 1 at the bottom
    const z = 1 / (0.07 + d);
    for (const l of line) l.length = 0;
    for (let x = 0; x < cols; x++) {
      if (clear.has(r * 10_000 + x)) continue;
      const wx = ((x - cols / 2) * z) / 26;
      let h =
        Math.sin(wx * 1.6 + z * 2.6 - t * 1.5) * 0.5 +
        Math.sin(wx * -0.8 + z * 4.7 - t * 1.05) * 0.32 +
        Math.sin(wx * 3.1 + z * 1.3 + t * 0.7) * 0.18;
      for (const p of ripples) {
        const age = t - p.t;
        const dist = Math.hypot(x - p.x, (r - p.y) * 2.1);
        if (dist < age * 14) h += Math.sin(dist * 0.75 - age * 9) * Math.exp(-age * 0.8 - dist * 0.045) * 1.3;
      }
      const v = (h * (0.3 + 0.7 * d) + 1) / 2 - (1 - d) * 0.12;
      const level = Math.max(0, Math.min(levels - 1, Math.floor(v * levels)));
      if (level) (line[level][x] = ramp[level]);
    }
    for (let l = 1; l < levels; l++) {
      if (!line[l].length) continue;
      pen.fillStyle = colors[l];
      pen.fillText(Array.from(line[l], (c) => c ?? ' ').join(''), 0, r * ch);
    }
  }
}

let seaOn = false;
let last = 0;
function frame(ms: number) {
  if (!seaOn) return;
  if (ms - last > 1000 / 24) {
    last = ms;
    draw(ms / 1000);
  }
  requestAnimationFrame(frame);
}
new IntersectionObserver(([e]) => {
  seaOn = e.isIntersecting && !calm;
  if (seaOn) requestAnimationFrame(frame);
}).observe(hero);
let lastRipple = 0;
hero.addEventListener('pointermove', (e) => {
  const now = performance.now();
  if (calm || now - lastRipple < 110) return;
  const h = hero.getBoundingClientRect();
  const y = (e.clientY - h.top) / ch;
  if (y < horizon) return;
  lastRipple = now;
  ripples.push({ x: (e.clientX - h.left) / cw, y, t: now / 1000 });
  if (ripples.length > 10) ripples.shift();
});
new ResizeObserver(() => resize()).observe(hero);
document.addEventListener('kalipso:theme', () => {
  paintColors();
  if (!seaOn) draw(performance.now() / 1000);
});
document.fonts.ready.then(resize);

// The prompt above the title types itself.
const boot = $('#boot');
const words = 'kalipso ~/your-project';
boot.textContent = calm ? `❯ ${words}` : '❯ ';
if (!calm) words.split('').forEach((c, i) => setTimeout(() => (boot.textContent += c), 500 + i * 70));

// ---- The replay ----

const esc = (s: string) => s.replace(/[&<>]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c]!);
const screen = $('#screen');
const panes = $$('.dp', screen);
const footEl = $('.dfoot', screen);
const popEl = $('.dpop', screen);
const keyEl = $('.dkey', screen);
const caption = $('#caption');
const VERSION = document.body.dataset.version;
const STOP = Symbol('stop');
let token = 0;
let instant = false;

const wait = (ms: number) =>
  instant ? Promise.resolve() : new Promise<void>((ok, no) => {
    const mine = token;
    setTimeout(() => (mine === token ? ok() : no(STOP)), ms);
  });
const tabs = (n: number, list: string[], on = 0) =>
  ($('.dtabs', panes[n - 1]).innerHTML = list.map((t, i) => `<span${i === on ? ' class="on"' : ''}>${t}</span>`).join(''));
const body = (n: number, html: string) => ($('.dbody', panes[n - 1]).innerHTML = html);
const caret = '<span class="caret"> </span>';
let mode = 'Editor';
let branch = '<b class="mg">⎇ main</b>';
const foot = (hints = '') =>
  (footEl.innerHTML = `<span class="mode">${mode}</span><b>Find</b><b>Search</b><b>Keys▴</b><b>Claude▴</b><b>Skills▴</b><b>Git▴</b><b>Theme▴</b><span style="flex:1">${hints}</span>${branch}<span>v${VERSION}</span>`);
function focus(n: number) {
  panes.forEach((p, i) => p.classList.toggle('on', i === n - 1));
  mode = ['', 'Files', 'Editor', 'Terminal'][n];
  foot();
}
function pop(title: string, html = '') {
  popEl.hidden = !title;
  popEl.innerHTML = title ? `<b class="dt">${title}</b>${html}` : '';
}
async function press(combo: string) {
  keyEl.innerHTML = combo.split('+').map((k) => `<kbd>${esc(k)}</kbd>`).join('<i>+</i>');
  keyEl.classList.add('show');
  if (!instant) setTimeout(() => keyEl.classList.remove('show'), 1100);
  else keyEl.classList.remove('show');
  await wait(420);
}
async function type(set: (text: string) => void, text: string) {
  for (let i = 1; i <= text.length; i++) {
    set(text.slice(0, i));
    await wait(48);
  }
}

const tree = (open = '', marks = false) =>
  [
    `<span class="m">▾</span> src${marks ? '          <span class="y">•</span>' : ''}`,
    '    main.rs',
    '    sea.rs',
    open === 'wave' ? `<span class="hl">    wave.rs   </span>${marks ? '   <span class="y">M</span>' : ''}` : '    wave.rs',
    '<span class="m">▾</span> tests',
    '    waves.rs',
    '  Cargo.toml',
    '  README.md',
  ].join('\n');
const k = (s: string) => `<span class="mg">${s}</span>`;
const ty = (s: string) => `<span class="y">${s}</span>`;
const num = (s: string) => `<span class="g">${s}</span>`;
const fn = (s: string) => `<span class="b">${s}</span>`;
/** History before the replay's commit. */
const GRAPH = `<span class="y">●</span> fix(sea): keep the h…\n<span class="m">│</span> <span class="b">●</span> <span class="m">(origin/waves)</span>\n<span class="m">├─╯</span>\n<span class="g">●</span> feat: first waves\n<span class="m">│</span>\n<span class="g">●</span> chore: init`;
const OLD = [
  `${k('use')} std::f32::consts::TAU;`,
  '',
  '<span class="m">/// One swell of the sea.</span>',
  `${k('pub fn')} ${fn('swell')}(x: ${ty('f32')}) -> ${ty('f32')} {`,
  `    ${k('let')} height = ${num('1.0')};`,
  `    height * (x * TAU / ${num('40.0')}).sin()`,
  '}',
];
const NEW = [...OLD.slice(0, 3), `${k('pub fn')} ${fn('swell')}(x: ${ty('f32')}, height: ${ty('f32')}) -> ${ty('f32')} {`, ...OLD.slice(5)];
const code = (lines: string[], opts: { sel?: [number, number]; changed?: number } = {}) =>
  lines
    .map((l, i) => {
      const n = i + 1;
      const gutter = n === opts.changed ? '<span class="y">▎</span>' : ' ';
      const inSel = opts.sel && n >= opts.sel[0] && n <= opts.sel[1];
      return `<span class="m">${String(n).padStart(2)}</span>${gutter}${inSel ? `<span class="hl">${l || ' '}</span>` : l}`;
    })
    .join('\n');
const claudeHead = '<span class="m">claude · opus 5.5 · xhigh</span>\n<span class="m">─────────────────────────</span>\n';

type Step = { chapter?: string; caption: string; hold: number; run: () => Promise<void> | void };
const STEPS: Step[] = [
  {
    chapter: 'open',
    caption: '<b>kalipso ~/code/tide</b> opens the project in three panes: Files, Editor and Terminal.',
    hold: 2200,
    run() {
      branch = '<b class="mg">⎇ main</b>';
      tabs(1, ['Files', 'Changes', 'History']);
      body(1, tree());
      tabs(2, []);
      body(2, '\n\n   <span class="m">Ctrl+P finds a file.\n   Alt+F searches the project.\n   F1 lists every command.</span>');
      tabs(3, ['Claude']);
      body(3, `${claudeHead}<span class="a">&gt;</span> ${caret}`);
      pop('');
      focus(2);
    },
  },
  {
    caption: '<b>Ctrl+P</b> finds a file by fuzzy name, from anywhere.',
    hold: 300,
    async run() {
      await press('Ctrl+P');
      const list = (q: string) => {
        const files = ['src/main.rs', 'src/sea.rs', 'src/wave.rs', 'tests/waves.rs', 'Cargo.toml'].filter((f) => [...q].every((c) => f.includes(c)));
        pop('Find file', `\n <span class="a">&gt;</span> ${esc(q)}${caret}\n\n${files.map((f, i) => (i === 0 ? ` <span class="sel"> ${f.padEnd(40)}</span>` : `  ${f}`)).join('\n')}\n`);
      };
      list('');
      await wait(500);
      await type(list, 'wav');
    },
  },
  {
    caption: '<b>Enter</b> opens it, and the tree reveals the open file.',
    hold: 1700,
    async run() {
      await press('Enter');
      pop('');
      tabs(2, ['wave.rs']);
      body(2, code(OLD));
      body(1, tree('wave'));
    },
  },
  {
    chapter: 'ask',
    caption: '<b>Shift+↓</b> selects lines, as in VS Code.',
    hold: 900,
    async run() {
      await press('Shift+↓');
      for (let end = 4; end <= 7; end++) {
        body(2, code(OLD, { sel: [4, end] }));
        await wait(130);
      }
    },
  },
  {
    caption: '<b>Alt+K</b> mentions the file and the selected lines in Claude’s prompt. Then you just ask.',
    hold: 600,
    async run() {
      await press('Alt+K');
      focus(3);
      const mention = '<span class="b">@src/wave.rs#L4-7</span> ';
      body(3, `${claudeHead}<span class="a">&gt;</span> ${mention}${caret}`);
      await wait(400);
      await type((t) => body(3, `${claudeHead}<span class="a">&gt;</span> ${mention}${esc(t)}${caret}`), 'make the height a\n  parameter');
    },
  },
  {
    caption: 'Claude reads the file, then proposes its edit as a diff in the editor, against the file as it is.',
    hold: 2200,
    async run() {
      await press('Enter');
      const asked = `${claudeHead}<span class="a">&gt;</span> <span class="b">@src/wave.rs#L4-7</span> make the height a\n  parameter\n\n`;
      body(3, `${asked}<span class="y">●</span> Reading src/wave.rs`);
      await wait(900);
      body(3, `${asked}<span class="g">●</span> Read src/wave.rs\n<span class="y">●</span> Proposing an edit…`);
      await wait(700);
      body(3, `${asked}<span class="g">●</span> Read src/wave.rs\n<span class="g">●</span> Proposed an edit to src/wave.rs\n  <span class="m">Waiting for you in the editor</span>`);
      tabs(2, ['wave.rs', 'wave.rs (proposed)'], 1);
      body(
        2,
        [
          ...OLD.slice(0, 3).map((l, i) => `<span class="m">${String(i + 1).padStart(2)}</span>  ${l}`),
          `<span class="del"><span class="r"> 4-</span> ${OLD[3]} </span>`,
          `<span class="del"><span class="r"> 5-</span> ${OLD[4]} </span>`,
          `<span class="add"><span class="g"> 4+</span> ${NEW[3]} </span>`,
          `<span class="m"> 5</span>  ${OLD[5]}`,
          `<span class="m"> 6</span>  ${OLD[6]}`,
        ].join('\n'),
      );
      focus(2);
      foot('<span class="m">Ctrl+S accepts · Alt+W rejects</span>');
    },
  },
  {
    chapter: 'accept',
    caption: '<b>Ctrl+S</b> accepts it, and Claude writes the file. The gutter and the tree mark what changed.',
    hold: 2000,
    async run() {
      await press('Ctrl+S');
      tabs(2, ['wave.rs']);
      body(2, code(NEW, { changed: 4 }));
      body(1, tree('wave', true));
      body(3, `${claudeHead}<span class="g">●</span> Updated src/wave.rs\n  <span class="m">swell() now takes the height.</span>\n\n<span class="a">&gt;</span> ${caret}`);
      branch = '<b class="mg">⎇ main</b> <span class="y">1 changed</span>';
      foot();
    },
  },
  {
    chapter: 'commit',
    caption: '<b>Alt+←</b> walks back into the Files pane, and <b>Alt+2</b> picks its Changes tab: every changed file, with its lines.',
    hold: 1400,
    async run() {
      await press('Alt+←');
      focus(1);
      tabs(1, ['Files', 'Changes', 'History'], 2);
      body(1, GRAPH);
      await press('Alt+2');
      tabs(1, ['Files', 'Changes', 'History'], 1);
      body(1, ' 1 changed  <span class="g">+1</span> <span class="r">-2</span>\n\n<span class="m"> Changes</span>\n ○ wave.rs <span class="m">src</span>  <span class="g">+1</span> <span class="r">-2</span> <span class="y">M</span>\n\n <span class="sel"> c Commit </span> <span class="hl"> P PR </span>');
    },
  },
  {
    caption: '<b>c</b> asks Claude for Conventional Commits, one per change, with no AI attribution.',
    hold: 1900,
    async run() {
      await press('c');
      for (const s of '⠋⠙⠹⠸⠼⠴') {
        pop('Commit', `\n  <span class="a">${s}</span> Claude is writing the commits…\n`);
        await wait(220);
      }
      pop('');
      tabs(2, ['wave.rs', 'commits'], 1);
      body(2, `<span class="g">feat</span>(wave): take the swell's height as a\n  parameter\n\n<span class="m">The height was fixed at 1.0. Callers\nnow choose it.</span>\n\n<span class="m">  src/wave.rs</span>`);
      focus(2);
      foot('<span class="m">y commits · Esc cancels</span>');
    },
  },
  {
    caption: '<b>y</b> commits with your own git and identity. History draws it on the branch graph.',
    hold: 2300,
    async run() {
      await press('y');
      tabs(2, ['wave.rs']);
      body(2, code(NEW));
      body(1, tree('wave'));
      branch = '<b class="mg">⎇ main</b> <span class="g">↑1</span>';
      focus(1);
      tabs(1, ['Files', 'Changes', 'History'], 2);
      body(
        1,
        `<span class="a">◉</span> <span class="hl">feat(wave): take th…</span>\n  <span class="m">(HEAD -&gt; main)  now</span>\n${GRAPH}`,
      );
    },
  },
  {
    chapter: 'agents',
    caption: '<b>Alt+T</b> opens a tab and asks what to run: a shell, Claude Code, Codex and ten more agents, in as many tabs as you like.',
    hold: 1300,
    async run() {
      await press('Alt+→');
      focus(2);
      await press('Alt+→');
      focus(3);
      await press('Alt+T');
      const names = ['Terminal', 'Claude Code', 'Codex', 'Antigravity CLI', 'OpenCode', 'Copilot CLI', 'Aider', '…'];
      pop('New tab', `\n${names.map((n, i) => (i === 0 ? ` <span class="sel"> ${i + 1}  ${n.padEnd(26)}</span>` : `  ${n === '…' ? ' ' : i + 1}  ${n}`)).join('\n')}\n`);
    },
  },
  {
    caption: '<b>1</b> picks a terminal for the tests, next to Claude. Any mix of agents works the same way. <b>Shift+←/→</b> switch tabs.',
    hold: 2600,
    async run() {
      await press('1');
      pop('');
      tabs(3, ['Claude', 'Terminal'], 1);
      body(3, `<span class="b">~/code/tide</span> <span class="a">❯</span> ${caret}`);
      await wait(300);
      await type((t) => body(3, `<span class="b">~/code/tide</span> <span class="a">❯</span> ${esc(t)}${caret}`), 'cargo test');
      await wait(300);
      body(
        3,
        `<span class="b">~/code/tide</span> <span class="a">❯</span> cargo test\n<span class="g">   Compiling</span> tide v0.1.0\n<span class="g">    Finished</span> test in 0.84s\n\nrunning 4 tests\ntest swell_rises ... <span class="g">ok</span>\ntest swell_falls ... <span class="g">ok</span>\ntest flat_sea ... <span class="g">ok</span>\ntest tide_turns ... <span class="g">ok</span>\n\ntest result: <span class="g">ok</span>. 4 passed\n\n<span class="b">~/code/tide</span> <span class="a">❯</span> ${caret}`,
      );
    },
  },
];

const chapterList = $('#chapters');
const chapters = STEPS.flatMap((s, i) => (s.chapter ? [{ name: s.chapter, start: i }] : []));
chapterList.innerHTML = chapters.map((c, i) => `<li><button data-chapter="${i}">${i + 1} ${c.name}</button></li>`).join('');
const chapterButtons = $$('button', chapterList);
const playButton = $('#play');
let at = 0;
let wanted = !calm; // whether the visitor wants it playing
let visible = false;

function mark(i: number) {
  const c = chapters.findLastIndex((ch) => ch.start <= i);
  const end = chapters[c + 1]?.start ?? STEPS.length;
  chapterButtons.forEach((b, j) => {
    b.classList.toggle('on', j === c);
    b.style.setProperty('--p', j < c ? '100%' : j === c ? `${((i - chapters[c].start + 1) / (end - chapters[c].start)) * 100}%` : '0%');
  });
  caption.innerHTML = STEPS[i].caption;
}
async function loop() {
  const mine = ++token;
  try {
    while (mine === token) {
      mark(at);
      await STEPS[at].run();
      await wait(STEPS[at].hold);
      at = (at + 1) % STEPS.length;
    }
  } catch (e) {
    if (e !== STOP) throw e;
  }
}
/** Rebuilds the screen as it is before step i, then plays step i, or just shows it when paused. */
async function jump(i: number) {
  const mine = ++token;
  instant = true;
  for (let j = 0; j < i; j++) await STEPS[j].run();
  instant = false;
  if (mine !== token) return;
  at = i;
  if (wanted && visible) return loop();
  instant = true;
  await STEPS[i].run();
  instant = false;
  mark(i);
}
function setPlaying(on: boolean) {
  wanted = on;
  playButton.textContent = on ? '❚❚' : '▶';
  playButton.setAttribute('aria-label', on ? 'Pause' : 'Play');
  if (on) jump(at);
  else token++;
}
playButton.addEventListener('click', () => setPlaying(!wanted));
chapterList.addEventListener('click', (e) => {
  const b = (e.target as Element).closest<HTMLElement>('[data-chapter]');
  if (b) jump(chapters[Number(b.dataset.chapter)].start);
});
new IntersectionObserver(
  ([e]) => {
    visible = e.isIntersecting;
    if (visible && wanted) jump(at);
    else token++;
  },
  { threshold: 0.35 },
).observe(screen);
setPlaying(wanted);

// ---- The Alt+T menu ----

const menu = $$('.menu button');
const panels = $$('[data-panel]');
const agents = $('#agents');
function choose(i: number, focus = false) {
  if (!menu[i]) return;
  menu.forEach((b, j) => b.classList.toggle('on', i === j));
  panels.forEach((p, j) => (p.hidden = i !== j));
  if (focus) menu[i].focus();
}
$('.menu').addEventListener('click', (e) => {
  const b = (e.target as Element).closest<HTMLElement>('[data-agent]');
  if (b) choose(Number(b.dataset.agent));
});
let agentsInView = false;
new IntersectionObserver(([e]) => (agentsInView = e.isIntersecting), { threshold: 0.5 }).observe(agents);
document.addEventListener('keydown', (e) => {
  if (!agentsInView || e.ctrlKey || e.altKey || e.metaKey || e.target instanceof HTMLInputElement || !$('#palette').hidden) return;
  const current = menu.findIndex((b) => b.classList.contains('on'));
  const i = e.key === 'ArrowDown' ? current + 1 : e.key === 'ArrowUp' ? current - 1 : menu.findIndex((b) => b.querySelector('b')!.textContent === e.key);
  if (i < 0 || i >= menu.length) return;
  e.preventDefault();
  choose(i, true);
});
