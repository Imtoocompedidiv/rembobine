// Measures the machine on this computer and prints a table. Needs
// `npm run guest` and `npm run build`; with a Chromium browser in CHROME, also
// times the page itself.

import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { cpus } from 'node:os';
import { fileURLToPath } from 'node:url';
import { Machine } from '../web/machine.js';

const root = new URL('..', import.meta.url);
const read = (path) => new Uint8Array(readFileSync(new URL(path, root)));
const PROMPT = '~ # ';
const JUMPS = 300;

const rows = [];
const row = (what, value) => rows.push([what, value]);
const ms = (n) => `${n < 10 ? n.toFixed(1) : Math.round(n)} ms`;
const millions = (n) => (n / 1e6).toFixed(1);

function spread(times) {
  times.sort((a, b) => a - b);
  const at = (part) => times[Math.min(times.length - 1, Math.floor(part * times.length))];
  return `median ${ms(at(0.5))}, 95th percentile ${ms(at(0.95))}, longest ${ms(at(1))}`;
}

function time(work) {
  const start = performance.now();
  work();
  return performance.now() - start;
}

// Always the same places, so that two runs can be compared.
let seed = 1;
function random(below) {
  seed = (seed * 48271) % 2147483647;
  return Math.floor((seed / 2147483647) * below);
}

// --- Native ------------------------------------------------------------------

const BOOT_STEPS = 12_000_000;
const cli = ['run', '-q', '--release', '-p', 'rembobine-cli', '--', 'boot', 'target/guest', String(BOOT_STEPS)];
const best = (runs, measure) => Math.min(...Array.from({ length: runs }, measure));
const native = best(5, () => {
  const output = execFileSync('cargo', cli, { cwd: fileURLToPath(root), encoding: 'utf8' });
  return Number(output.match(/, ([\d.]+) s,/)[1]) * 1000;
});
row('Boot, native', `${ms(native)} for ${millions(BOOT_STEPS)} M steps, ${Math.round(BOOT_STEPS / native / 1000)} M steps/s`);

// --- WebAssembly, in Node ----------------------------------------------------

const module = await WebAssembly.compile(read('web/rembobine.wasm'));
const guest = {
  image: read('target/guest/linux'),
  initramfs: read('target/guest/initramfs'),
  symbols: read('target/guest/symbols'),
  budget: 192 << 20,
};

async function powerOn() {
  const machine = new Machine((await WebAssembly.instantiate(module)).exports);
  machine.start(guest);
  return machine;
}

function untilPrompt(machine) {
  const tail = () => new TextDecoder().decode(machine.sent(Math.max(0, machine.sentBefore - 8)).bytes);
  do machine.run(machine.step + (1 << 18));
  while (!tail().endsWith(PROMPT));
}

function command(machine, line) {
  machine.type(new TextEncoder().encode(`${line}\r`));
  machine.run(machine.step + 1e6);
  untilPrompt(machine);
}

let machine;
let bootSteps;
let boot = Infinity;
for (let i = 0; i < 5; i += 1) {
  machine = await powerOn();
  boot = Math.min(boot, time(() => untilPrompt(machine)));
  bootSteps = machine.step;
}
row('Boot to the shell, WebAssembly', `${ms(boot)} for ${millions(bootSteps)} M steps, ${Math.round(bootSteps / boot / 1000)} M steps/s`);

command(machine, 'ledger');
const loop = machine.step;
const running = time(() => command(machine, 'i=0; while [ $i -lt 60000 ]; do i=$((i+1)); done'));
row('Shell loop, WebAssembly', `${Math.round((machine.step - loop) / running / 1000)} M steps/s over ${millions(machine.step - loop)} M steps`);

const { end } = machine;
const { snapshots, snapshotBytes } = machine.takes();
row('Recording', `${millions(end)} M steps, ${snapshots} snapshots in ${Math.round(snapshotBytes / 1e6)} MB`);

const go = (step) => {
  machine.seek(step);
  machine.run(step);
};
row(`${JUMPS} jumps to random instants`, spread(Array.from({ length: JUMPS }, () => {
  const step = random(end);
  return time(() => go(step));
})));
row(`${JUMPS} steps back from there`, spread(Array.from({ length: JUMPS }, () => {
  const step = 1 + random(end - 1);
  go(step);
  return time(() => go(step - 1));
})));
row(`${JUMPS} clicks on random characters`, spread(Array.from({ length: JUMPS }, () => {
  const { steps } = machine.sent();
  const step = steps[random(steps.length)];
  return time(() => {
    go(step);
    machine.instant();
  });
})));

// --- Who wrote it last --------------------------------------------------------

function find(kind, a) {
  if (!machine.search(kind, a, 0n)) return null;
  for (;;) {
    const { done, step } = machine.searchStep();
    if (done) return step;
  }
}
const [accounts] = machine.findSymbols('accounts');
const balance = BigInt(`0x${accounts.address}`) + 12n;
const text = new TextDecoder().decode(machine.sent().bytes);
const printed = machine.sent().steps[text.indexOf('768')];
go(printed);
let found;
const tour = time(() => {
  found = find('write', balance);
});
row('Last writer, guided tour', `${ms(tour)}, ${millions(printed - found)} M steps earlier`);

// Bytes the kernel wrote at some time, from the far end of the recording.
const [first] = machine.findSymbols('init_task');
const searches = [];
for (let i = 0; i < 40; i += 1) {
  go(end);
  const address = BigInt(`0x${first.address}`) + BigInt(random(0x20000) & ~7);
  searches.push(time(() => find('write', address)));
}
row('Last writer, 40 kernel addresses', spread(searches));

// --- The page -----------------------------------------------------------------

if (process.env.CHROME) {
  const { chromium } = await import('playwright-core');
  const { serve } = await import('./serve.mjs');
  const server = await serve(4730);
  const browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
  const times = [];
  for (let i = 0; i < 5; i += 1) {
    const page = await (await browser.newContext()).newPage();
    await page.goto('http://localhost:4730/rembobine/');
    await page.locator('#tours button:enabled').first().waitFor({ timeout: 120_000 });
    times.push(await page.evaluate(() => performance.now()));
    await page.context().close();
  }
  row(`Page opened to shell, ${browser.version()}`, `${spread(times)} (local server)`);
  await browser.close();
  server.close();
}

console.log(`${cpus()[0].model.trim()}, Node ${process.versions.node}\n`);
const width = Math.max(...rows.map(([what]) => what.length));
for (const [what, value] of rows) console.log(`${what.padEnd(width)}  ${value}`);
