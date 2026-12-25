// The machine's WebAssembly module, wrapped so that the rest of the page never
// sees a pointer.

export const STOP = { target: 0, slept: 1, breakpoint: 2, powerOff: 3, reboot: 4, asleep: 5 };

export class Machine {
  static async load(source) {
    const { instance } = await WebAssembly.instantiateStreaming(source, {});
    return new Machine(instance.exports);
  }

  constructor(exports) {
    this.wasm = exports;
  }

  // Calls `use` with a copy of each byte array placed in the module's memory.
  lend(arrays, use) {
    const { allocate, release, memory } = this.wasm;
    const lent = arrays.map((bytes) => [allocate(bytes.length), bytes.length]);
    lent.forEach(([at], i) => new Uint8Array(memory.buffer).set(arrays[i], at));
    try {
      return use(...lent.flat());
    } finally {
      lent.forEach(([at, length]) => release(at, length));
    }
  }

  result(length) {
    return new Uint8Array(this.wasm.memory.buffer, this.wasm.result_ptr(), length).slice();
  }

  json(length) {
    return JSON.parse(new TextDecoder().decode(this.result(length)));
  }

  start({ image, initramfs, symbols, budget }) {
    const failure = this.lend([image, initramfs, symbols], (...parts) =>
      this.wasm.start(...parts, budget),
    );
    if (failure) throw new Error(failure === 1 ? 'the kernel image cannot be loaded' : 'the symbol file is damaged');
  }

  run(target, live = false) {
    return this.wasm.run(target, live ? 1 : 0);
  }

  runToBreakpoint(target, live = false) {
    return this.wasm.run_to_breakpoint(target, live ? 1 : 0);
  }

  get step() {
    return this.wasm.step();
  }

  get end() {
    return this.wasm.end();
  }

  get current() {
    return this.wasm.current();
  }

  get halted() {
    return this.wasm.halted() !== 0;
  }

  get clock() {
    return this.wasm.clock();
  }

  get inputWaiting() {
    return this.wasm.input_waiting() !== 0;
  }

  get sentBefore() {
    return this.wasm.sent_before();
  }

  type(bytes) {
    return this.lend([bytes], (at, length) => this.wasm.type_bytes(at, length)) !== 0;
  }

  seek(step) {
    this.wasm.seek(step);
  }

  seekTake(take, step) {
    this.wasm.seek_take(take, step);
  }

  characters(count) {
    const bytes = this.result(count * 9);
    return { steps: new Float64Array(bytes.buffer, 0, count), bytes: bytes.slice(count * 8) };
  }

  // Characters sent along the current take, from the `skip`-th on.
  sent(skip = 0) {
    return this.characters(this.wasm.sent(skip));
  }

  typed() {
    return this.characters(this.wasm.typed());
  }

  follow({ steps, bytes }) {
    const packed = new Uint8Array(steps.length * 9);
    packed.set(new Uint8Array(Float64Array.from(steps).buffer));
    packed.set(bytes, steps.length * 8);
    this.lend([packed], (at) => this.wasm.follow(at, steps.length));
  }

  digest() {
    return new TextDecoder().decode(this.result(this.wasm.digest()));
  }

  instant() {
    return this.json(this.wasm.instant());
  }

  takes() {
    return this.json(this.wasm.takes());
  }

  activity(take, skip) {
    return this.result(this.wasm.activity(take, skip));
  }

  memory(address, length) {
    return this.json(this.wasm.guest_memory(address, length));
  }

  findSymbols(part) {
    return this.lend([new TextEncoder().encode(part)], (at, length) =>
      this.json(this.wasm.find_symbols(at, length)),
    );
  }

  // Returns how many breakpoints are set.
  toggleBreakpoint(pc) {
    return this.wasm.toggle_breakpoint(pc);
  }

  clearBreakpoints() {
    this.wasm.clear_breakpoints();
  }

  // Searches run one interval at a time, so that the caller can report
  // progress and give up.
  search(kind, a, b = 0n) {
    const kinds = { write: 0, execute: 1, register: 2, breakpoint: 3 };
    return this.wasm.search(kinds[kind], a, b) !== 0;
  }

  searchStep() {
    const found = this.wasm.search_step();
    if (found === -2) return { done: false };
    return { done: true, step: found === -1 ? null : found };
  }
}
