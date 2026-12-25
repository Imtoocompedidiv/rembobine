// Runs the machine away from the page, so that neither ever waits for the
// other.
//
// The page sends orders, each with an identifier, and receives one answer to
// each. While the machine moves, the worker also reports its position and the
// characters it sent. An order that moves the machine replaces the movement in
// progress, whose own order is then answered with null.

import { Machine, STOP } from './machine.js';

// A few milliseconds of work: short enough to answer orders promptly.
const SLICE = 1 << 18;
const TURN_MS = 12;
const REPORT_MS = 50;
// A replay of the past lasts about this long, whatever the distance.
const PLAY_MS = 9000;

let machine;
let breakpoints = 0;

// What the machine is doing: a function that does a little of it and returns
// how long to wait before doing more, or null when the machine is at rest.
let movement = null;
// Answers the order that started the movement.
let settle = () => {};
let mode = 'paused';
// Where the visitor is while a search moves the machine about.
let origin = null;

let halted = false;
let timer = 0;
let queued = false;
const channel = new MessageChannel();
channel.port1.onmessage = () => {
  queued = false;
  work();
};

function wake(delay = 0) {
  clearTimeout(timer);
  if (delay > 0) timer = setTimeout(work, delay);
  else if (!queued) {
    queued = true;
    channel.port2.postMessage(null);
  }
}

function work() {
  if (queued || !movement) return;
  const until = performance.now() + TURN_MS;
  let delay = 0;
  while (movement && delay === 0 && performance.now() < until) delay = movement();
  if (delay > 0 || performance.now() - reported.at > REPORT_MS) report();
  if (movement) wake(delay);
}

// Starts a movement and promises its result.
function move(name, start) {
  settle(null);
  origin = null;
  mode = name;
  return new Promise((resolve) => {
    settle = resolve;
    movement = start();
    wake();
  });
}

function rest(value) {
  movement = null;
  mode = 'paused';
  const answer = settle;
  settle = () => {};
  report();
  answer(value);
  return 0;
}

const arrival = (extra = {}) => ({ instant: machine.instant(), ...extra });

// --- At the end of history -------------------------------------------------

// The guest measures time by the instructions it runs. Its clock may fall
// behind the visitor's, never run ahead of it.
function live() {
  let offset = performance.now() - machine.clock;
  let wakeAt = 0;
  // Leaves the instruction where a breakpoint stopped the machine.
  if (breakpoints && machine.step > 0) machine.run(machine.step + 1, true);

  return () => {
    const typing = machine.inputWaiting;
    if (!typing && performance.now() < wakeAt) return wakeAt - performance.now();
    const target = machine.step + SLICE;
    const stop = breakpoints ? machine.runToBreakpoint(target, true) : machine.run(target, true);
    if (stop === STOP.breakpoint) return rest(arrival({ breakpoint: true }));
    if (stop >= STOP.powerOff) {
      halted = true;
      return rest(arrival({ halted: true }));
    }
    const ahead = machine.clock + offset - performance.now();
    if (typing || ahead < -50) {
      // A key is delivered at the guest's next look at its console, up to two
      // of its seconds away: go there at once and set the clocks again.
      offset -= ahead;
      return 0;
    }
    if (stop !== STOP.slept || ahead <= 0) return 0;
    wakeAt = performance.now() + Math.min(ahead, 2000);
    return wakeAt - performance.now();
  };
}

// --- Travelling ------------------------------------------------------------

function travel(step, take = machine.current) {
  if (take === machine.current) machine.seek(step);
  else machine.seekTake(take, step);
  return () => {
    const stop = machine.run(Math.min(step, machine.step + SLICE));
    if (machine.step < step && stop < STOP.powerOff) return 0;
    halted = machine.halted;
    return rest(arrival());
  };
}

// Shows the past again at a pace that can be followed.
function play() {
  const from = machine.step;
  const since = performance.now();
  const rate = Math.max(4000, (machine.end - from) / PLAY_MS);
  return () => {
    const target = Math.min(machine.end, from + (performance.now() - since) * rate);
    machine.run(Math.min(target, machine.step + SLICE));
    if (machine.step >= machine.end) {
      halted = machine.halted;
      rest({ present: true });
    }
    return machine.step >= target ? 16 : 0;
  };
}

function toNextBreakpoint() {
  const from = machine.step;
  machine.run(from + 1);
  return () => {
    const stop = machine.runToBreakpoint(Math.min(machine.end, machine.step + SLICE));
    if (stop === STOP.breakpoint) return rest(arrival({ from }));
    if (machine.step < machine.end) return 0;
    halted = machine.halted;
    return rest({ present: true });
  };
}

function search({ kind, a, b = 0, nudge = 0 }) {
  const from = machine.step;
  origin = from;
  if (!machine.search(kind, BigInt(a), BigInt(b))) {
    return () => rest(arrival({ unmapped: true }));
  }
  return () => {
    const { done, step } = machine.searchStep();
    if (!done) return 0;
    origin = null;
    movement = travel(step === null ? from : Math.max(0, step + nudge));
    const answer = settle;
    settle = (value) => answer(value && { ...value, from, found: step !== null });
    return 0;
  };
}

// --- Reporting -------------------------------------------------------------

const reported = { at: 0, take: 0, sent: 0, epochs: [] };

// Sends only what the page does not have. It forgets the characters and the
// epochs past `from`, then appends the rest.
function report() {
  const takes = machine.takes();
  const take = takes.current;
  if (take !== reported.take) Object.assign(reported, { take, sent: 0 });

  const sent = { from: reported.sent, ...machine.sent(reported.sent) };
  // The last epoch may have been incomplete.
  const from = Math.max(0, (reported.epochs[take] ?? 0) - 1);
  const activity = { from, bytes: machine.activity(take, from) };
  const typed = machine.typed();
  postMessage({
    type: 'position',
    mode,
    halted,
    step: origin ?? machine.step,
    reached: machine.step,
    end: machine.end,
    clock: machine.clock,
    takes,
    sent,
    activity,
    typed,
  });
  reported.at = performance.now();
  reported.sent += sent.bytes.length;
  reported.epochs[take] = from + activity.bytes.length / 2;
}

// --- Orders ----------------------------------------------------------------

const orders = {
  // Powers the machine on; with a script, replays another session up to a step.
  async start({ module, guest, budget, script, step }) {
    machine = await Machine.load(fetch(module));
    machine.start({ ...guest, budget });
    if (script) machine.follow(script);
    return script ? move('travel', () => travel(step)) : null;
  },

  live: () => (halted ? arrival({ halted }) : move('live', live)),
  goto: ({ step, take }) => move('travel', () => travel(step, take)),
  play: () => move('play', play),
  search: (order) => move('search', () => search(order)),
  nextBreakpoint: () => move('travel', toNextBreakpoint),

  // Types here and now. In the past, this starts a new take.
  type({ bytes }) {
    const branched = machine.type(bytes);
    if (branched) halted = false;
    if (movement) wake();
    return branched;
  },

  pause() {
    if (origin === null) {
      rest(null);
      return arrival();
    }
    const back = origin;
    origin = null;
    return move('travel', () => travel(back));
  },

  toggleBreakpoint({ pc }) {
    breakpoints = machine.toggleBreakpoint(BigInt(pc));
    return arrival();
  },

  clearBreakpoints() {
    machine.clearBreakpoints();
    breakpoints = 0;
    return arrival();
  },

  memory: ({ address, length }) => machine.memory(BigInt(address), length),
  symbols: ({ part }) => machine.findSymbols(part),
  session: () => ({ script: machine.typed(), digest: machine.digest() }),
};

onmessage = async ({ data: { id, order, ...parameters } }) => {
  try {
    postMessage({ type: 'answer', id, value: await orders[order](parameters) });
  } catch (error) {
    postMessage({ type: 'failure', id, message: String(error?.message ?? error) });
  }
};
