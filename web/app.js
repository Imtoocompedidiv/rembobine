// The page: receives what the machine did, shows one instant of it, and turns
// the visitor's gestures into orders.

import { Console, keyBytes } from './console.js';
import { byId, h, reducedMotion } from './dom.js';
import { characterName, Inspector } from './inspector.js';
import { decode, encode } from './link.js';
import { Tape } from './tape.js';
import { choose, count, decimals, language, t, translate } from './text.js';
import { answered, order, tours } from './tours.js';

const SNAPSHOT_BUDGET = 192 << 20;
// How long the tape takes to run back to a chosen instant.
const REWIND_MS = 420;

// --- The worker ------------------------------------------------------------

const worker = new Worker('worker.js', { type: 'module' });
const waiting = new Map();
let orders = 0;

function ask(order, parameters = {}, transfer = []) {
  orders += 1;
  const id = orders;
  worker.postMessage({ id, order, ...parameters }, transfer);
  return new Promise((resolve, reject) => waiting.set(id, { resolve, reject }));
}

worker.onmessage = ({ data }) => {
  if (data.type === 'position') {
    receive(data);
    return;
  }
  const { resolve, reject } = waiting.get(data.id);
  waiting.delete(data.id);
  if (data.type === 'answer') resolve(data.value);
  else reject(new Error(data.message));
};
worker.onerror = (event) => fail(event.message || 'worker error');

// --- State -----------------------------------------------------------------

// The last report of the machine.
let machine = { mode: 'starting', step: 0, end: 0, clock: 0, halted: false };
// The instant on display, or null in the present; its step while travelling.
let instant = null;
let shown = 0;
let animation = null;
let booted = false;
let pointed = null;
let breakpoints = 0;
let trail = [];
const watchers = new Set();

const terminal = new Console(byId('terminal'), {
  choose: (index) => goTo(terminal.steps[index]),
  point: (index) => {
    pointed = index;
    drawStatus();
  },
});
const tape = new Tape(byId('tape'), { travel: (step, take) => scrub(step, take) });

function receive(report) {
  machine = report;
  terminal.receive(report.sent);
  tape.receive(report);
  // A report can arrive just before the answer that takes the page to the past.
  if (!instant && !animation && report.step >= report.end) shown = report.step;
  if (report.mode === 'play') shown = report.step;
  draw();
  for (const watcher of [...watchers]) watcher();
}

// --- Drawing ---------------------------------------------------------------

let drawing = 0;
function draw() {
  if (drawing) return;
  drawing = requestAnimationFrame(() => {
    drawing = 0;
    const inspecting = instant !== null;
    terminal.draw(shown, { inspecting, follow: !inspecting });
    byId('terminal').classList.toggle('past', shown < machine.end);
    tape.step = shown;
    tape.draw();
    drawCounter();
    drawStatus();
    drawTransport();
    drawTakes();
  });
}

function drawCounter() {
  const digits = String(Math.round(shown)).padStart(10, '0');
  const zeros = digits.search(/[1-9]|.$/);
  const counter = byId('counter');
  if (counter.dataset.digits !== digits) {
    counter.dataset.digits = digits;
    counter.replaceChildren(
      ...[...digits].map((digit, i) => h('span', { class: i < zeros ? 'zero' : null }, digit)),
    );
  }
  const clock = instant ? instant.clock : machine.clock;
  byId('clock').textContent = t.clock(decimals(clock / 1000, 2));
  const slider = byId('tape');
  slider.setAttribute('aria-valuenow', Math.round(shown));
  slider.setAttribute('aria-valuemax', machine.end);
  slider.setAttribute('aria-valuetext', t.tapeValue(count(Math.round(shown)), count(machine.end)));
}

function status() {
  if (pointed !== null && pointed >= 0) {
    return t.pointed(characterName(terminal.bytes[pointed]), count(terminal.steps[pointed]));
  }
  if (machine.mode === 'starting') return '';
  if (machine.mode === 'search') return t.searching(count(machine.reached));
  if (machine.mode === 'play') return t.playing;
  if (instant && shown < machine.end) return t.past;
  if (machine.halted) return t.halted;
  if (!booted) return t.booting;
  return instant ? t.past : t.live;
}

function drawStatus() {
  const text = status();
  if (text) byId('status').textContent = text;
  byId('present').hidden = !instant || (machine.halted && shown >= machine.end);
  document.body.dataset.mode = instant ? 'past' : machine.halted ? 'halted' : machine.mode;
}

function drawTakes() {
  const { takes, current, snapshots, snapshotBytes } = machine.takes ?? {};
  if (!takes) return;
  const select = byId('takes');
  if (select.childElementCount !== takes.length || select.lang !== language) {
    select.lang = language;
    select.replaceChildren(
      ...takes.map(({ parent, start }, i) =>
        h('option', { value: i }, parent === undefined ? t.takeName(1) : t.branchName(i + 1, count(start))),
      ),
    );
  }
  select.value = String(current);
  select.disabled = takes.length < 2;
  byId('kept').textContent = t.kept(count(snapshots), count(Math.round(snapshotBytes / 1e6)));
}

// --- Moving about ----------------------------------------------------------

function arrived(value, arrival) {
  if (!value) return null;
  if (value.present) return toLive();
  if (value.unmapped) arrival = t.arrivals.unmapped;
  if (value.breakpoint) arrival = t.arrivals.breakpoint;
  show(value.instant, arrival);
  return value;
}

function show(next, arrival) {
  instant = next;
  instant.stopped = machine.halted && next.step >= machine.end;
  byId('welcome').hidden = true;
  byId('instant').hidden = false;
  inspector.breakpoints = breakpoints;
  inspector.show(instant, arrival);
  drawReturn();
  slideTo(next.step);
}

// Runs the tape from what is on display to the instant just reached.
function slideTo(step) {
  cancelAnimationFrame(animation);
  animation = null;
  const from = shown;
  const settle = () => {
    shown = step;
    draw();
    requestAnimationFrame(() => terminal.reveal());
  };
  // Between neighbours there is nothing to see go by.
  const passing = Math.abs(terminal.sentBefore(from) - terminal.sentBefore(step));
  if (reducedMotion() || passing < 3) {
    settle();
    return;
  }
  const start = performance.now();
  const frame = (now) => {
    const part = Math.min(1, (now - start) / REWIND_MS);
    if (part === 1) {
      animation = null;
      settle();
      return;
    }
    const eased = 1 - (1 - part) ** 3;
    shown = from + (step - from) * eased;
    draw();
    animation = requestAnimationFrame(frame);
  };
  animation = requestAnimationFrame(frame);
}

async function goTo(step, { take, arrival, keep = true } = {}) {
  remember(keep);
  return arrived(await ask('goto', { step, take }), arrival);
}

// Remembers where the visitor was, for the way back.
function remember(keep) {
  if (!keep) return;
  if (instant) trail.push(instant.step);
  trail = trail.slice(-20);
}

function drawReturn() {
  const button = byId('return');
  const last = trail.at(-1);
  button.hidden = last === undefined || last === instant?.step;
  if (!button.hidden) button.textContent = t.back(count(last));
}

// While the visitor drags, only the last wish counts.
let wish = null;
let scrubbing = false;
async function scrub(step, take) {
  wish = { step, take };
  cancelAnimationFrame(animation);
  animation = null;
  shown = step;
  draw();
  if (scrubbing) return;
  scrubbing = true;
  trail = [];
  while (wish) {
    const { step: to, take: on } = wish;
    wish = null;
    const value = await ask('goto', { step: to, take: on });
    if (!value) continue;
    shown = to;
    show(value.instant);
  }
  scrubbing = false;
}

async function toLive(take) {
  const wanted = take ?? machine.takes.current;
  const { end } = machine.takes.takes[wanted];
  if (!(await ask('goto', { step: end, take: wanted }))) return;
  leavePast();
  watchLive();
}

function leavePast() {
  cancelAnimationFrame(animation);
  animation = null;
  instant = null;
  trail = [];
  shown = machine.step;
  byId('welcome').hidden = tour !== null;
  byId('instant').hidden = true;
  draw();
  requestAnimationFrame(() => terminal.toBottom());
}

// The machine runs until it meets a breakpoint, stops, or is sent elsewhere.
async function watchLive() {
  const value = await ask('live');
  if (value) arrived(value);
}

async function type(bytes) {
  if (machine.mode === 'travel' || machine.mode === 'search' || !machine.takes) return;
  if (machine.halted && (!instant || instant.step >= machine.end)) return;
  await ask('type', { bytes });
  if (instant || machine.mode !== 'live') {
    leavePast();
    watchLive();
  }
}

async function search(parameters, found, absent) {
  remember(true);
  const value = await ask('search', parameters);
  if (!value?.found) trail.pop();
  if (!value) return;
  arrived(value, value.found ? found(count(value.from - value.instant.step)) : absent);
  byId('headline').scrollIntoView({ block: 'nearest' });
}

// --- Actions of the inspector ----------------------------------------------

const actions = {
  toggleBreakpoint: async (pc) => {
    const { instant: next } = await ask('toggleBreakpoint', { pc: `0x${pc}` });
    const before = new Set(instant.code.filter((line) => line.breakpoint).map((line) => line.pc));
    breakpoints += before.has(pc) ? -1 : 1;
    show(next, inspector.arrival);
    drawTransport();
  },
  clearBreakpoints: async () => {
    const { instant: next } = await ask('clearBreakpoints');
    breakpoints = 0;
    show(next, inspector.arrival);
  },
  // To the moment the frame above this one was created.
  toCall: (frame, name) => {
    const trap = frame.entered === 'trap';
    const order = {
      kind: 'execute',
      a: `0x${trap ? frame.handler : frame.pc}`,
      b: `0x${frame.sp}`,
      // The instruction that trapped is the one before the handler's first.
      nudge: trap ? -1 : 0,
    };
    return search(order, () => (trap ? t.arrivals.trap : t.arrivals.call(name)), t.arrivals.noCall);
  },
  whoWrote: (address, name) =>
    search(
      { kind: 'write', a: `0x${address}` },
      (distance) => t.arrivals.write(name, distance),
      t.arrivals.noWrite(name),
    ),
  whoSet: (index, name) =>
    search(
      { kind: 'register', a: index },
      (distance) => t.arrivals.register(name, distance),
      t.arrivals.noRegister(name),
    ),
  memory: (address, length) => ask('memory', { address, length }),
  symbols: (part) => ask('symbols', { part }),
};

const sources = {};
const inspector = new Inspector(actions, (file, line) => sources[file]?.[line - 1]?.trim());

// --- Transport -------------------------------------------------------------

const icons = {
  start: 'M3 3h2v14H3zM17 3v14L6 10z',
  previousBreakpoint: 'M10 3v14L2 10zM18 3v14l-8-7z',
  previousCharacter: 'M12 4v12l-8-6zM14 4h3v12h-3z',
  stepBack: 'M13 4v12l-9-6z',
  pause: 'M5 3h4v14H5zM11 3h4v14h-4z',
  play: 'M5 3l12 7-12 7z',
  stepForward: 'M7 4v12l9-6z',
  nextCharacter: 'M3 4h3v12H3zM8 4v12l8-6z',
  nextBreakpoint: 'M2 3v14l8-7zM10 3v14l8-7z',
  present: 'M10 4a6 6 0 100 12 6 6 0 000-12z',
};

const transport = {
  start: () => goTo(0, { keep: false }),
  previousBreakpoint: () =>
    search({ kind: 'breakpoint', a: 0 }, () => t.arrivals.breakpoint, t.arrivals.noBreakpoint),
  previousCharacter: () => goTo(terminal.steps[terminal.sentBefore(here()) - 1], { keep: false }),
  stepBack: () => goTo(here() - 1, { keep: false }),
  pause: async () => arrived(await ask('pause')),
  play: () => playAgain(),
  stepForward: () => goTo(here() + 1, { keep: false }),
  nextCharacter: () => goTo(nextCharacter(), { keep: false }),
  nextBreakpoint: async () => arrived(await ask('nextBreakpoint'), t.arrivals.breakpoint),
  present: () => toLive(),
};

const here = () => (instant ? instant.step : machine.step);
const nextCharacter = () => terminal.steps[terminal.sentBefore(here() + 1)];

async function playAgain() {
  if (shown >= machine.end) {
    toLive();
    return;
  }
  const playing = ask('play');
  leavePast();
  const value = await playing;
  if (value?.present) toLive();
}

function drawTransport() {
  const step = here();
  const past = step < machine.end;
  // A search is stopped with the same key as the live machine.
  const searching = machine.mode === 'search';
  const stoppable = searching || (!instant && !machine.halted);
  const usable = {
    start: step > 0,
    previousBreakpoint: breakpoints > 0 && step > 0,
    previousCharacter: terminal.length > 0 && terminal.steps[0] < step,
    stepBack: step > 0,
    pause: stoppable,
    play: Boolean(instant) && !(machine.halted && !past),
    stepForward: Boolean(instant) && past,
    nextCharacter: Boolean(instant) && nextCharacterExists(step),
    nextBreakpoint: breakpoints > 0 && Boolean(instant) && past,
    present: Boolean(instant) && (past || !machine.halted),
  };
  for (const button of byId('transport').children) {
    const { action } = button.dataset;
    button.disabled = !usable[action];
    const label = action === 'pause' && searching ? 'stopSearch' : action;
    button.querySelector('span').textContent = t.buttons[label];
    if (action === 'pause') button.hidden = Boolean(instant) && !searching;
    if (action === 'play') button.hidden = !instant || searching;
  }
}

function nextCharacterExists(step) {
  return terminal.sentBefore(step + 1) < terminal.length;
}

function buildTransport() {
  const bar = byId('transport');
  for (const [action, path] of Object.entries(icons)) {
    const className = action.endsWith('Breakpoint') ? 'needs-breakpoint' : null;
    const onclick = () => transport[action]();
    const button = h('button', { type: 'button', class: className, 'data-action': action, onclick });
    button.innerHTML = `<svg viewBox="0 0 20 20" aria-hidden="true"><path d="${path}"/></svg><span></span>`;
    bar.append(button);
  }
}

// --- Tours -----------------------------------------------------------------

let tour = null;

// What a tour may do: the visitor's own gestures, as promises.
const guide = {
  type: (text) => type(new TextEncoder().encode(text)),
  end: () => machine.end,
  goto: (step) => goTo(step),
  symbols: actions.symbols,
  whoWrote: actions.whoWrote,

  // Waits until the text on the console satisfies a condition.
  until: (condition) =>
    new Promise((resolve) => {
      const look = () => {
        const tail = terminal.bytes.subarray(Math.max(0, terminal.length - 4000), terminal.length);
        const text = new TextDecoder().decode(tail);
        if (instant || !condition(text)) return;
        watchers.delete(look);
        resolve(text);
      };
      watchers.add(look);
      look();
    }),

  untilHalted: () =>
    new Promise((resolve) => {
      const look = () => {
        if (!machine.halted) return;
        watchers.delete(look);
        resolve();
      };
      watchers.add(look);
      look();
    }),

  async command(line) {
    const before = terminal.sentBefore(here());
    await guide.type(`${line}\r`);
    await guide.until((text) => terminal.length > before + line.length + 2 && answered(text));
  },

  toText: (text, skip = 0) => goTo(terminal.steps[terminal.find(text) + skip]),

  toSystemCall: () => actions.toCall(instant.stack.find((frame) => frame.cause === 'system call')),
};

async function startTour(name) {
  if (instant) await toLive();
  tour = { name, steps: tours[name](), at: 0, busy: false };
  byId('welcome').hidden = true;
  drawTour();
  byId('tour').querySelector('button').focus();
}

function drawTour() {
  const panel = byId('tour');
  panel.hidden = tour === null;
  byId('welcome').hidden = tour !== null || instant !== null;
  if (!tour) return;
  const { title, steps } = t.tours[tour.name];
  const [text, next] = steps[tour.at];
  const advance = async () => {
    const mine = tour;
    mine.busy = true;
    drawTour();
    await mine.steps[mine.at](guide);
    if (tour !== mine) return;
    mine.busy = false;
    mine.at += 1;
    drawTour();
    byId('inspector').scrollTop = 0;
  };
  const leave = () => {
    tour = null;
    drawTour();
  };
  panel.replaceChildren(
    h('h2', {}, title),
    h('p', {}, text),
    h(
      'div',
      { class: 'actions' },
      next
        ? h('button', { type: 'button', class: 'main', disabled: tour.busy, onclick: advance }, next)
        : h('button', { type: 'button', class: 'main', onclick: leave }, t.tours.done),
      next && h('button', { type: 'button', onclick: leave }, t.tours.leave),
    ),
  );
}

function drawWelcome() {
  byId('tours').replaceChildren(
    ...order.map((name) =>
      h(
        'li',
        {},
        h(
          'button',
          { type: 'button', onclick: () => startTour(name), disabled: !booted },
          h('strong', {}, t.tours[name].title),
          h('span', {}, t.tours[name].summary),
        ),
      ),
    ),
  );
}

// --- Keyboard --------------------------------------------------------------

const controls = 'input, textarea, select, button, a, [role="slider"], #code';

document.addEventListener('keydown', (event) => {
  if (event.defaultPrevented || event.isComposing) return;
  const inTerminal = event.target === byId('terminal') || event.target === byId('typing');
  if (!inTerminal && event.target.closest(controls)) return;
  if (!inTerminal && event.key === 'Tab') return;
  // In the past, the arrows walk from character to character.
  if (instant && ['ArrowLeft', 'ArrowRight'].includes(event.key)) {
    event.preventDefault();
    const name = event.key === 'ArrowLeft' ? 'previousCharacter' : 'nextCharacter';
    const button = byId('transport').querySelector(`[data-action="${name}"]`);
    if (!button.disabled) transport[name]();
    return;
  }
  const bytes = keyBytes(event);
  if (!bytes) return;
  // Shift + Tab always leaves the terminal, and Tab does in the past.
  if (event.key === 'Tab' && (event.shiftKey || instant)) return;
  event.preventDefault();
  if (instant && event.key === 'Escape') {
    toLive();
    return;
  }
  type(bytes);
});

function listenToPhones() {
  const field = byId('typing');
  byId('keyboard').addEventListener('click', () => field.focus());
  field.addEventListener('input', () => {
    const bytes = new TextEncoder().encode(field.value.replace(/\n/g, '\r'));
    field.value = '';
    if (bytes.length) type(bytes);
  });
  for (const button of document.querySelectorAll('.keys [data-key]')) {
    button.addEventListener('click', () => {
      type(keyBytes({ key: button.dataset.key, ctrlKey: 'control' in button.dataset }));
    });
  }
}

byId('tape').addEventListener('keydown', (event) => {
  const step = here();
  const far = Math.round(machine.end / 50);
  const to = {
    ArrowLeft: step - 1,
    ArrowDown: step - 1,
    ArrowRight: step + 1,
    ArrowUp: step + 1,
    PageUp: step + far,
    PageDown: step - far,
    Home: 0,
    End: machine.end,
  }[event.key];
  if (to === undefined) return;
  event.preventDefault();
  goTo(Math.max(0, Math.min(machine.end, to)), { keep: false });
});

// --- Links -----------------------------------------------------------------

async function share() {
  const { script, digest } = await ask('session');
  const hash = encode({ script, digest, step: here() });
  history.replaceState(null, '', hash);
  const button = byId('share');
  try {
    await navigator.clipboard.writeText(location.href);
    button.textContent = t.shared;
  } catch {
    button.textContent = t.shareFailed;
  }
  setTimeout(() => {
    button.textContent = t.share;
  }, 2500);
}

addEventListener('hashchange', () => {
  if (decode(location.hash)) location.reload();
});

// --- Starting --------------------------------------------------------------

async function fetchFile(name) {
  const response = await fetch(`guest/${name}`);
  if (!response.ok) throw new Error(`${response.url} ${response.status}`);
  return response;
}

async function fetchGuest() {
  const sizes = await (await fetchFile('sizes.json')).json();
  const total = Object.values(sizes).reduce((sum, size) => sum + size);
  let done = 0;
  const load = async (name) => {
    const { body } = await fetchFile(`${name}.gz`);
    const chunks = [];
    for (let reader = body.getReader(), part; !(part = await reader.read()).done; ) {
      chunks.push(part.value);
      done += part.value.length;
      byId('status').textContent = t.loading(decimals(Math.min(done, total) / 1e6, 1), decimals(total / 1e6, 1));
    }
    const file = new Blob(chunks);
    // Some servers declare the compression, and the browser then undoes it.
    const [first, second] = new Uint8Array(await file.slice(0, 2).arrayBuffer());
    const packed = first === 0x1f && second === 0x8b;
    const stream = packed ? file.stream().pipeThrough(new DecompressionStream('gzip')) : file.stream();
    return new Uint8Array(await new Response(stream).arrayBuffer());
  };
  const [image, initramfs, symbols] = await Promise.all(['linux', 'initramfs', 'symbols'].map(load));
  return { image, initramfs, symbols };
}

async function fetchSources() {
  for (const name of ['ledger.c', 'guess.c']) {
    const response = await fetch(`guest/${name}`);
    if (response.ok) sources[`guest/programs/${name}`] = (await response.text()).split('\n');
  }
}

function fail(reason) {
  byId('welcome').hidden = false;
  byId('instant').hidden = true;
  byId('welcome').replaceChildren(
    h('h2', {}, t.failureTitle),
    h('p', {}, t.failureText(reason)),
    h('button', { type: 'button', class: 'main', onclick: () => location.reload() }, t.retry),
  );
}

async function start() {
  const link = decode(location.hash);
  const guest = await fetchGuest();
  const parts = Object.values(guest).map((bytes) => bytes.buffer);
  const parameters = { module: 'rembobine.wasm', guest, budget: SNAPSHOT_BUDGET };
  if (link) {
    booted = true;
    drawWelcome();
    const value = await ask('start', { ...parameters, ...link }, parts);
    const { digest } = await ask('session');
    shown = value.instant.step;
    arrived(value, digest.startsWith(link.digest) ? t.arrivals.link : t.arrivals.changed);
    return;
  }
  await ask('start', parameters, parts);
  const boot = () => {
    if (!terminal.endsWith('~ # ')) return;
    booted = true;
    watchers.delete(boot);
    drawWelcome();
  };
  watchers.add(boot);
  watchLive();
}

function redraw() {
  translate();
  for (const button of document.querySelectorAll('[data-language]')) {
    button.setAttribute('aria-pressed', String(button.dataset.language === language));
  }
  drawWelcome();
  drawTour();
  inspector.render();
  if (instant) {
    inspector.loadMemory();
    drawReturn();
  }
  draw();
}

buildTransport();
listenToPhones();
redraw();
byId('present').addEventListener('click', () => toLive());
byId('return').addEventListener('click', () => goTo(trail.pop(), { keep: false }));
byId('share').addEventListener('click', share);
byId('takes').addEventListener('change', (event) => toLive(Number(event.target.value)));
byId('guide').addEventListener('click', async () => {
  tour = null;
  if (instant) await toLive();
  drawTour();
  byId('tours').querySelector('button')?.focus();
});
for (const button of document.querySelectorAll('[data-language]')) {
  button.addEventListener('click', () => {
    choose(button.dataset.language);
    redraw();
  });
}
fetchSources();
start().catch((error) => fail(error.message));
