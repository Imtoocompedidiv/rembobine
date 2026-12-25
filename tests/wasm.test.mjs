// The page and the command line must be the same machine. Boots Linux in the
// WebAssembly build, travels, and compares digests of the whole state with
// those of the native build. Needs `npm run guest` and `npm run build`.

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { Machine } from '../web/machine.js';

const root = new URL('..', import.meta.url);
const guest = (name) => new Uint8Array(readFileSync(new URL(`target/guest/${name}`, root)));

async function powerOn() {
  const { instance } = await WebAssembly.instantiate(readFileSync(new URL('web/rembobine.wasm', root)));
  const machine = new Machine(instance.exports);
  machine.start({
    image: guest('linux'),
    initramfs: guest('initramfs'),
    symbols: guest('symbols'),
    budget: 128 << 20,
  });
  return machine;
}

function untilPrompt(machine) {
  const text = () => new TextDecoder().decode(machine.sent().bytes);
  while (!text().endsWith('~ # ')) {
    assert.ok(machine.step < 1e9, text());
    machine.run(machine.step + 1e6);
  }
}

test('WebAssembly and native code reach the same states', async () => {
  const machine = await powerOn();
  untilPrompt(machine);
  const boot = machine.step;
  machine.type(new TextEncoder().encode('ledger\r'));
  machine.run(boot + 1e6);
  untilPrompt(machine);
  const { end } = machine;

  // Reached out of order, by travelling.
  const steps = [end, 1000, end - 1, Math.floor(end / 2), boot, boot + 777_777, 54_321_000];
  const digests = new Map();
  for (const step of steps) {
    machine.seek(step);
    machine.run(step);
    digests.set(step, machine.digest());
  }

  const sorted = [...steps].sort((a, b) => a - b);
  const native = execFileSync(
    'cargo',
    ['run', '-q', '--release', '-p', 'rembobine-cli', '--', 'digests', 'target/guest', `${boot}=ledger\\r`, ...sorted.map(String)],
    { cwd: fileURLToPath(root), encoding: 'utf8' },
  );
  const wasm = sorted.map((step) => `${step} ${digests.get(step)}\n`).join('');
  assert.equal(wasm, native);
  assert.equal(machine.takes().divergences, 0);
});
