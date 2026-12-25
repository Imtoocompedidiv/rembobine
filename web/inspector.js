// The instant under the head: what the instruction does, how the machine got
// there, its code, registers and memory.

import { byId, h } from './dom.js';
import { count, decimals, t } from './text.js';

// Where the sources can be read, by the first folder of their path. Kernel
// paths have no prefix of their own.
const SOURCES = [
  ['busybox/', 'https://elixir.bootlin.com/busybox/1.37.0/source/'],
  ['musl/', 'https://elixir.bootlin.com/musl/v1.2.5/source/'],
  ['guest/', 'https://github.com/Imtoocompedidiv/rembobine/blob/main/guest/'],
  ['', 'https://elixir.bootlin.com/linux/v6.18.70/source/'],
];
const PAGE = 16 * 8;

export class Inspector {
  // `actions` moves the machine and answers questions about it; `source` gives
  // the lines of a program of ours, or nothing.
  constructor(actions, source) {
    this.actions = actions;
    this.source = source;
    this.instant = null;
    this.previous = null;
    this.register = null;
    this.memory = null;
    this.byte = null;
    this.tabs();
    this.registerPanel();
    this.memoryPanel();
  }

  show(instant, arrival) {
    // After a single step, the registers it changed stand out.
    const neighbour = this.instant && Math.abs(this.instant.step - instant.step) === 1;
    this.previous = neighbour ? this.instant.registers : null;
    this.instant = instant;
    this.arrival = arrival;
    this.render();
    this.loadMemory();
  }

  render() {
    if (!this.instant) return;
    byId('headline').textContent = headline(this.instant);
    byId('where').textContent = where(this.instant);
    const arrival = byId('arrival');
    arrival.textContent = this.arrival ?? '';
    arrival.hidden = !this.arrival;
    byId('announcement').textContent = [this.arrival, headline(this.instant)].filter(Boolean).join(' ');
    this.renderStack();
    this.renderCode();
    this.renderRegisters();
    this.renderControl();
  }

  // --- Call stack ----------------------------------------------------------

  renderStack() {
    const { stack } = this.instant;
    const items = [];
    let program = null;
    for (const frame of stack) {
      if (frame.entered === 'trap') {
        const name = t.crossings[frame.cause] ?? t.crossings.other;
        const go = () => this.actions.toCall(frame, null);
        items.push(h('li', { class: 'crossing' }, h('button', { type: 'button', onclick: go }, name)));
      }
      if (frame.program && frame.program !== program) {
        program = frame.program;
        items.push(h('li', { class: 'program' }, programName(program, this.instant.process)));
      }
      const functions = frame.functions.length ? frame.functions : [{ name: hex(frame.pc) }];
      for (const [i, active] of functions.entries()) {
        const present = items.every((item) => item.className === 'program');
        // An inlined function was never called: only the real one has a moment.
        const reachable = frame.entered === 'call' && i === functions.length - 1;
        const go = () => this.actions.toCall(frame, calledFrom(stack, frame));
        const name = h('code', {}, active.name);
        items.push(
          h(
            'li',
            { class: present ? 'present' : active.inlined ? 'inlined' : null },
            reachable
              ? h('button', { type: 'button', title: t.goToCall(calledFrom(stack, frame)), onclick: go }, name)
              : h('span', {}, name),
            sourceLink(active),
          ),
        );
      }
    }
    if (!items.length) items.push(h('li', { class: 'empty' }, t.noStack));
    byId('stack').replaceChildren(...items);
    const merged = stack.some((frame) => frame.functions.some((active) => active.inlined));
    byId('stack-note').textContent = merged ? t.inlined : '';
  }

  // --- Code ----------------------------------------------------------------

  renderCode() {
    const { code, pc } = this.instant;
    const list = byId('code');
    const rows = [];
    let place = null;
    for (const line of code) {
      if (line.line && `${line.file}:${line.line}` !== place) {
        place = `${line.file}:${line.line}`;
        const text = this.source(line.file, line.line);
        rows.push(
          h('div', { class: 'place' }, sourceLink(line) ?? place, text && h('code', {}, text)),
        );
      }
      const here = line.pc === pc;
      const toggle = () => this.actions.toggleBreakpoint(line.pc);
      const label = (line.breakpoint ? t.removeBreakpoint : t.addBreakpoint)(hex(line.pc));
      rows.push(
        h(
          'div',
          { class: here ? 'insn here' : 'insn', 'aria-current': here && 'step' },
          h('button', {
            type: 'button',
            class: 'margin',
            'aria-label': label,
            'aria-pressed': String(Boolean(line.breakpoint)),
            tabindex: here || line.breakpoint ? '0' : '-1',
            onclick: toggle,
          }),
          h('span', { class: 'address' }, line.pc.slice(-6)),
          h('span', { class: 'mnemonic' }, line.mnemonic),
          h('span', { class: 'operands' }, line.operands, line.symbol && h('i', {}, ` ${symbolName(line)}`)),
        ),
      );
      if (here) rows.push(this.operandValues(line));
    }
    if (!rows.length) rows.push(h('p', { class: 'empty' }, t.noCode));
    list.replaceChildren(...rows.filter(Boolean));
    const here = list.querySelector('.here');
    if (here) {
      // Centred, but starting on a whole row under the name of its source line.
      const wanted = here.offsetTop - list.clientHeight / 2;
      const first = [...list.querySelectorAll('.insn')].find((row) => row.offsetTop >= wanted);
      list.scrollTop = first.offsetTop - 26;
    }

    const set = code.filter((line) => line.breakpoint).length || this.breakpoints;
    byId('breakpoints').replaceChildren(
      this.breakpoints ? t.breakpoints(set) : t.breakpointHint,
      ...(this.breakpoints
        ? [' ', h('button', { type: 'button', onclick: () => this.actions.clearBreakpoints() }, t.clearBreakpoints)]
        : []),
    );
  }

  // What the registers named by the present instruction hold.
  operandValues({ mnemonic, operands }) {
    const calls = this.instant.effect.kind === 'syscall' ? ['a7', 'a0', 'a1', 'a2'] : ['a7', 'a0'];
    const named = mnemonic === 'ecall' ? calls : operands.match(/\b[ast]\d+\b|\b(ra|sp|gp|tp)\b/g);
    const values = [...new Set(named)].map((name) => {
      const register = this.instant.registers.find((r) => r.name === name);
      return `${name} = ${register.symbol ? symbolName(register) : shortValue(register.value)}`;
    });
    return values.length ? h('div', { class: 'operand-values' }, values.join(', ')) : null;
  }

  // --- Registers -----------------------------------------------------------

  tabs() {
    const tabs = ['registers', 'control', 'memory'].map((name) => byId(`tab-${name}`));
    this.select = (chosen) => {
      for (const tab of tabs) {
        const selected = tab === chosen;
        tab.setAttribute('aria-selected', String(selected));
        tab.tabIndex = selected ? 0 : -1;
        byId(tab.getAttribute('aria-controls')).hidden = !selected;
      }
      if (chosen.id === 'tab-memory') this.loadMemory();
    };
    for (const tab of tabs) {
      tab.addEventListener('click', () => this.select(tab));
      tab.addEventListener('keydown', (event) => {
        const by = { ArrowLeft: tabs.length - 1, ArrowRight: 1 }[event.key];
        if (!by) return;
        const other = tabs[(tabs.indexOf(tab) + by) % tabs.length];
        this.select(other);
        other.focus();
      });
    }
  }

  registerPanel() {
    this.registerGrid = h('div', { class: 'grid' });
    this.registerDetail = h('div', { class: 'detail' });
    byId('registers').append(this.registerGrid, this.registerDetail);
  }

  renderRegisters() {
    const { registers, pc } = this.instant;
    const all = [{ name: 'pc', value: pc }, ...registers];
    const focused = this.registerGrid.contains(document.activeElement);
    this.registerGrid.replaceChildren(
      ...all.map((register) => {
        const old = this.previous?.find((r) => r.name === register.name);
        const changed = old && old.value !== register.value;
        const chosen = register.name === this.register;
        const choose = () => {
          this.register = chosen ? null : register.name;
          this.renderRegisters();
        };
        const value = register.value.padStart(16, '0');
        const zeros = value.length - register.value.length;
        return h(
          'button',
          { type: 'button', class: changed ? 'changed' : null, 'aria-pressed': String(chosen), onclick: choose },
          h('b', {}, register.name),
          h('span', {}, h('i', {}, value.slice(0, zeros)), value.slice(zeros)),
        );
      }),
    );
    if (focused) this.registerGrid.querySelector('[aria-pressed="true"]')?.focus();
    this.renderRegisterDetail(all);
  }

  renderRegisterDetail(all) {
    const register = all.find((r) => r.name === this.register);
    if (!register) {
      this.registerDetail.replaceChildren(h('p', {}, t.pickRegister));
      return;
    }
    const value = BigInt(`0x${register.value}`);
    const meaning = register.symbol ? symbolName(register) : t.decimal(count(BigInt.asIntN(64, value)));
    const index = this.instant.registers.findIndex((r) => r.name === register.name) + 1;
    this.registerDetail.replaceChildren(
      h('p', {}, h('b', {}, register.name), ' ', h('code', {}, hex(register.value)), ' ', meaning),
      index > 0 &&
        h('button', { type: 'button', onclick: () => this.actions.whoSet(index, register.name) }, t.whoSet),
      value > 0xffffn && h('button', { type: 'button', onclick: () => this.look(register.value) }, t.seeMemory),
    );
  }

  // Control registers, each with what it says in words.
  renderControl() {
    byId('control').replaceChildren(
      h(
        'dl',
        {},
        ...this.instant.controls.map((register) =>
          h('div', {}, h('dt', {}, register.name), h('dd', {}, h('code', {}, hex(register.value)), ' ', meaning(register))),
        ),
      ),
    );
  }

  // --- Memory --------------------------------------------------------------

  memoryPanel() {
    const suggestions = h('datalist', { id: 'symbols' });
    const input = h('input', {
      type: 'text',
      list: 'symbols',
      autocapitalize: 'off',
      autocomplete: 'off',
      spellcheck: 'false',
      id: 'address',
    });
    input.addEventListener('input', async () => {
      if (input.value.length < 2) return;
      const found = await this.actions.symbols(input.value);
      suggestions.replaceChildren(...found.map(({ name }) => h('option', { value: name })));
    });
    const form = h('form', {}, h('label', { for: 'address' }), input, suggestions, h('button', { type: 'submit' }));
    form.addEventListener('submit', async (event) => {
      event.preventDefault();
      const text = input.value.trim();
      const found = (await this.actions.symbols(text)).find(({ name }) => name === text);
      if (found) this.look(found.address);
      else if (/^(0x)?[0-9a-f]{1,16}$/i.test(text)) this.look(text.replace(/^0x/i, ''));
      else this.memoryDetail.replaceChildren(h('p', {}, t.unknownAddress));
    });
    this.addressInput = input;
    this.memoryForm = form;
    this.memoryBytes = h('div', { class: 'bytes', role: 'group' });
    this.memoryDetail = h('div', { class: 'detail' });
    const page = (by) => () => this.look((BigInt(`0x${this.memory}`) + BigInt(by)).toString(16), true);
    this.pages = h(
      'div',
      { class: 'pages' },
      h('button', { type: 'button', onclick: page(-PAGE) }),
      h('button', { type: 'button', onclick: page(PAGE) }),
    );
    byId('memory').append(form, this.memoryBytes, this.memoryDetail, this.pages);
    this.memoryBytes.addEventListener('keydown', (event) => this.moveByte(event));
  }

  // Shows the memory around an address, with that byte selected.
  async look(address, scrolling = false) {
    const at = BigInt.asUintN(64, BigInt(`0x${address}`));
    this.memory = (at - (at % 16n)).toString(16);
    if (!scrolling) {
      this.byte = at.toString(16);
      this.select(byId('tab-memory'));
      this.addressInput.value = `0x${this.byte}`;
    }
    await this.loadMemory();
  }

  async loadMemory() {
    if (!this.instant || byId('memory').hidden) return;
    if (this.memory === null) {
      const sp = this.instant.registers[1].value;
      this.memory = (BigInt(`0x${sp}`) & ~15n).toString(16);
    }
    const wanted = this.memory;
    const window = await this.actions.memory(`0x${wanted}`, PAGE);
    if (wanted === this.memory) this.renderMemory(window);
  }

  renderMemory(window) {
    const [label, , , submit] = this.memoryForm.children;
    label.textContent = t.address;
    submit.textContent = t.show;
    this.pages.children[0].textContent = t.earlierBytes;
    this.pages.children[1].textContent = t.laterBytes;
    this.window = window;
    const base = BigInt(`0x${window.address}`);
    const lines = [];
    this.perLine = this.memoryBytes.clientWidth < 500 ? 8 : 16;
    for (let at = 0; at < window.bytes.length; at += this.perLine) {
      const bytes = window.bytes.slice(at, at + this.perLine);
      lines.push(
        h('span', { class: 'address' }, (base + BigInt(at)).toString(16).padStart(6, '0').slice(-6)),
        h(
          'span',
          { class: 'hex' },
          bytes.map((byte, i) => {
            const address = (base + BigInt(at + i)).toString(16);
            const chosen = address === this.byte;
            return h(
              'button',
              {
                type: 'button',
                'aria-pressed': String(chosen),
                'aria-label': `${hex(address)}, ${byte.toString(16).padStart(2, '0')}`,
                tabindex: chosen || (at + i === 0 && !this.byte) ? '0' : '-1',
                onclick: () => {
                  this.byte = address;
                  this.renderMemory(window);
                },
              },
              byte.toString(16).padStart(2, '0'),
            );
          }),
        ),
        h('span', { class: 'ascii', 'aria-hidden': 'true' }, bytes.map(printable).join('')),
      );
    }
    this.memoryBytes.replaceChildren(...(lines.length ? lines : [h('p', { class: 'empty' }, t.notMapped)]));
    this.renderMemoryDetail(window, base);
  }

  async renderMemoryDetail(window, base) {
    const offset = this.byte === null ? -1 : Number(BigInt(`0x${this.byte}`) - base);
    if (offset < 0 || offset >= window.bytes.length) {
      this.memoryDetail.replaceChildren(h('p', {}, t.pickByte));
      return;
    }
    const wanted = this.byte;
    const { symbol, offset: into } = await this.actions.memory(`0x${wanted}`, 1);
    if (wanted !== this.byte) return;
    const name = symbol ? symbolName({ symbol, offset: into }) : hex(wanted);
    const four = window.bytes.slice(offset - (offset % 4), offset - (offset % 4) + 4);
    const word = new DataView(Uint8Array.from([...four, 0, 0, 0]).buffer).getInt32(0, true);
    this.memoryDetail.replaceChildren(
      h('p', {}, h('b', {}, name), ' ', t.as32(count(word))),
      h('button', { type: 'button', onclick: () => this.actions.whoWrote(wanted, name) }, t.whoWrote),
    );
  }

  moveByte(event) {
    const by = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -this.perLine, ArrowDown: this.perLine }[event.key];
    const buttons = [...this.memoryBytes.querySelectorAll('button')];
    const at = buttons.indexOf(document.activeElement);
    if (!by || at < 0 || !buttons[at + by]) return;
    event.preventDefault();
    buttons[at + by].focus();
  }
}

// --- Words -------------------------------------------------------------------

export const hex = (digits) => `0x${digits}`;

// Small numbers in decimal, the rest as addresses.
function shortValue(digits) {
  const value = BigInt(`0x${digits}`);
  return value < 1n << 32n ? count(value) : hex(digits);
}

const printable = (byte) => (byte >= 0x20 && byte < 0x7f ? String.fromCharCode(byte) : '·');

export function symbolName({ symbol, offset }) {
  return offset ? `${symbol} + ${offset}` : symbol;
}

export function characterName(byte) {
  if (byte > 0x20 && byte < 0x7f) return t.quoted(String.fromCharCode(byte));
  return t.characters[byte] ?? t.otherCharacter(byte);
}

function headline({ step, effect, code, pc, stopped }) {
  const n = count(step);
  if (stopped) return t.headline.halted(n);
  const { kind } = effect;
  if (kind === 'print') return t.headline.print(n, characterName(effect.byte));
  if (kind === 'store' || (kind === 'load' && effect.value !== undefined)) {
    return t.headline[kind](n, shortValue(effect.value), effect.symbol ? symbolName(effect) : hex(effect.address));
  }
  if (kind === 'syscall' && effect.text?.trim()) return t.headline.write(n, t.quoted(firstLine(effect.text)));
  if (kind === 'syscall') return t.headline.syscall(n, effect.name ?? `#${effect.number}`);
  if (kind !== 'none' && t.headline[kind]) return t.headline[kind](n);
  const here = code.find((line) => line.pc === pc);
  return t.headline.none(n, here ? `${here.mnemonic} ${here.operands}`.trim() : '?');
}

function firstLine(text) {
  const [line, ...more] = text.trim().split('\n');
  return more.length ? `${line}…` : line;
}

const FLAGS = {
  sstatus: { 1: 'SIE', 5: 'SPIE', 8: 'SPP', 18: 'SUM', 19: 'MXR' },
  sie: { 1: 'SSIE', 5: 'STIE', 9: 'SEIE' },
  sip: { 1: 'SSIP', 5: 'STIP', 9: 'SEIP' },
};

function meaning({ name, value, trap, symbol, offset }) {
  const bits = BigInt(`0x${value}`);
  if (FLAGS[name]) {
    const set = Object.entries(FLAGS[name]).filter(([bit]) => (bits >> BigInt(bit)) & 1n);
    return set.map(([, flag]) => flag).join(' ');
  }
  if (name === 'scause') return t.crossings[trap] ?? trap;
  if (name === 'satp') return bits >> 60n === 8n ? t.pageTable(hex(((bits & ((1n << 44n) - 1n)) << 12n).toString(16))) : t.noPaging;
  return symbol ? symbolName({ symbol, offset }) : '';
}

function where({ mode, process, clock }) {
  const parts = [
    mode === 'user' ? t.userMode : t.kernelMode,
    process?.pid ? t.process(process.name, process.pid) : t.noProcess,
    t.clock(decimals(clock / 1000, 3)),
  ];
  const text = parts.join(', ');
  return `${text[0].toUpperCase()}${text.slice(1)}.`;
}

function programName(program, process) {
  if (program === 'linux') return 'Linux 6.18.70';
  if (program === 'busybox') return process?.name && process.name !== 'busybox' ? `${process.name} (BusyBox)` : 'BusyBox';
  return program;
}

// The function whose call created the frame above this one.
function calledFrom(stack, frame) {
  const above = stack[stack.indexOf(frame) - 1];
  return above?.functions.at(-1)?.name ?? hex(above?.pc ?? frame.pc);
}

function sourceLink({ file, line }) {
  // Compilers record a few files that no project contains.
  if (!file || file.startsWith('/')) return null;
  const [prefix, site] = SOURCES.find(([start]) => file.startsWith(start));
  const href = `${site}${file.slice(prefix.length)}#L${line}`;
  const label = `${file.split('/').pop()}:${line}`;
  return h('a', { class: 'source', href, target: '_blank', rel: 'noopener' }, label);
}
