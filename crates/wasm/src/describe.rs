//! Descriptions of the machine for the page, as JSON.

use crate::json::Json;
use rembobine::disasm::{disassemble, REGISTER_NAMES};
use rembobine::effect::{next_effect, system_call_name, trap_name, Effect};
use rembobine::isa::Insn;
use rembobine::symbols::{Kind, Place, Symbols};
use rembobine::unwind::{call_stack, current_process, names, Entered};
use rembobine::{Machine, Mode, Tape, EPOCH};

const LINES_BEFORE: usize = 24;
const LINES_AFTER: usize = 40;

pub fn instant(tape: &Tape, symbols: &Symbols, breakpoints: &[u64]) -> Vec<u8> {
    let machine = tape.machine();
    let state = &machine.state;
    let mut json = Json::default();
    json.object(|json| {
        json.key("step").number(state.steps as f64);
        json.key("end").number(tape.end() as f64);
        json.key("take").number(tape.current() as f64);
        json.key("clock").number(state.ticks() as f64 / 1e4);
        json.key("sentBefore").number(tape.sent_before() as f64);
        json.key("pc").hex(state.pc);
        json.key("mode").text(match state.mode {
            Mode::User => "user",
            Mode::Supervisor => "supervisor",
            Mode::Machine => "machine",
        });
        if let Some(process) = current_process(machine, symbols) {
            json.key("process").object(|json| {
                json.key("pid").number(process.pid as f64);
                json.key("name").text(&process.name);
            });
        }
        json.key("registers").array(|json| {
            for (i, name) in REGISTER_NAMES.iter().enumerate().skip(1) {
                json.object(|json| {
                    json.key("name").text(name);
                    value(json, symbols, state.x[i]);
                });
            }
        });
        json.key("controls").array(|json| {
            for (name, v) in [
                ("sstatus", state.mstatus),
                ("sepc", state.sepc),
                ("scause", state.scause),
                ("stval", state.stval),
                ("satp", state.satp),
                ("stvec", state.stvec),
                ("sscratch", state.sscratch),
            ] {
                json.object(|json| {
                    json.key("name").text(name);
                    value(json, symbols, v);
                });
            }
        });
        json.key("effect").object(|json| effect(json, machine, symbols));
        json.key("stack").array(|json| stack(json, machine, symbols));
        json.key("code").array(|json| code(json, machine, symbols, breakpoints));
    });
    json.finish()
}

fn place(json: &mut Json, place: Option<Place>) {
    if let Some(place) = place {
        json.key("file").text(place.file);
        json.key("line").number(place.line as f64);
    }
}

/// A 64-bit value, with the symbol it points into if it is an address.
fn value(json: &mut Json, symbols: &Symbols, v: u64) {
    json.key("value").hex(v);
    symbol(json, symbols, v);
}

fn symbol(json: &mut Json, symbols: &Symbols, address: u64) {
    if let Some((_, symbol)) = symbols.find(address) {
        json.key("symbol").text(&symbol.name);
        json.key("offset").number((address - symbol.start) as f64);
        json.key("variable").boolean(symbol.kind == Kind::Variable);
    }
}

fn effect(json: &mut Json, machine: &Machine, symbols: &Symbols) {
    let state = &machine.state;
    match next_effect(machine) {
        Effect::Internal => json.key("kind").text("none"),
        Effect::Interrupt(_) => json.key("kind").text("interrupt"),
        Effect::Load { address, size } => {
            json.key("kind").text("load");
            json.key("address").hex(address);
            json.key("size").number(size as f64);
            let mut bytes = [0; 8];
            if machine.peek(address, &mut bytes[..size as usize]) == size as usize {
                json.key("value").hex(u64::from_le_bytes(bytes));
            }
            symbol(json, symbols, address);
        }
        Effect::Store { address, size, value } => {
            json.key("kind").text("store");
            json.key("address").hex(address);
            json.key("size").number(size as f64);
            json.key("value").hex(value);
            symbol(json, symbols, address);
        }
        Effect::Print(byte) => {
            json.key("kind").text("print");
            json.key("byte").number(byte as f64);
        }
        Effect::ReadConsole => json.key("kind").text("read"),
        Effect::SetTimer(tick) => {
            json.key("kind").text("timer");
            json.key("clock").number(tick as f64 / 1e4);
        }
        Effect::Firmware(extension) => {
            json.key("kind").text("firmware");
            json.key("extension").hex(extension);
        }
        Effect::SystemCall { number } => {
            json.key("kind").text("syscall");
            json.key("number").number(number as f64);
            if let Some(name) = system_call_name(number) {
                json.key("name").text(name);
            }
            json.key("arguments").array(|json| state.x[10..13].iter().for_each(|&v| json.hex(v)));
        }
        Effect::Sleep => json.key("kind").text("sleep"),
    }
}

fn stack(json: &mut Json, machine: &Machine, symbols: &Symbols) {
    for frame in call_stack(machine, symbols) {
        json.object(|json| {
            json.key("pc").hex(frame.pc);
            json.key("sp").hex(frame.sp);
            match frame.entered {
                Entered::Present => {}
                Entered::Call => json.key("entered").text("call"),
                Entered::Trap { handler, cause } => {
                    json.key("entered").text("trap");
                    json.key("handler").hex(handler);
                    json.key("cause").text(trap_name(cause));
                }
            }
            if let Some((program, symbol)) = symbols.find(frame.pc) {
                json.key("program").text(&program.name);
                json.key("offset").number((frame.pc - symbol.start) as f64);
            }
            json.key("functions").array(|json| {
                for active in names(symbols, &frame) {
                    json.object(|json| {
                        json.key("name").text(active.function);
                        json.key("inlined").boolean(active.inlined);
                        place(json, active.place);
                    });
                }
            });
        });
    }
}

/// The instructions around the program counter, decoded from the start of the
/// function so that their boundaries are known.
fn code(json: &mut Json, machine: &Machine, symbols: &Symbols, breakpoints: &[u64]) {
    let here = machine.state.pc;
    let found = symbols.find(here);
    let mut before: Vec<(u64, u32, Insn)> = Vec::new();
    let mut pc = found.map_or(here, |(_, symbol)| symbol.start);
    while pc < here {
        let Some((bits, insn)) = machine.peek_insn(pc) else { break };
        before.push((pc, bits, insn));
        pc += insn.bytes();
    }
    // Data between instructions can throw the count off; then start here.
    if pc != here {
        before.clear();
        pc = here;
    }
    before.drain(..before.len().saturating_sub(LINES_BEFORE));
    let end = found.map_or(u64::MAX, |(_, symbol)| symbol.start + symbol.size);
    let mut after = Vec::new();
    while after.len() < LINES_AFTER && pc < end {
        let Some((bits, insn)) = machine.peek_insn(pc) else { break };
        after.push((pc, bits, insn));
        pc += insn.bytes();
    }

    for (pc, bits, insn) in before.into_iter().chain(after) {
        let text = disassemble(pc, insn);
        json.object(|json| {
            json.key("pc").hex(pc);
            json.key("bits").text(&if insn.bytes() == 2 {
                format!("{bits:04x}")
            } else {
                format!("{bits:08x}")
            });
            json.key("mnemonic").text(text.mnemonic);
            json.key("operands").text(&text.operands);
            if let Some(target) = text.target {
                json.key("target").hex(target);
                symbol(json, symbols, target);
            }
            if breakpoints.contains(&pc) {
                json.key("breakpoint").boolean(true);
            }
            if let Some((program, _)) = found {
                place(json, program.place(pc));
            }
        });
    }
}

pub fn takes(tape: &Tape) -> Vec<u8> {
    let mut json = Json::default();
    json.object(|json| {
        json.key("current").number(tape.current() as f64);
        json.key("epoch").number(EPOCH as f64);
        json.key("snapshots").number(tape.snapshot_count() as f64);
        json.key("snapshotBytes").number(tape.snapshot_bytes() as f64);
        json.key("divergences").number(tape.divergences() as f64);
        json.key("takes").array(|json| {
            for take in tape.takes() {
                json.object(|json| {
                    if let Some(parent) = take.parent {
                        json.key("parent").number(parent as f64);
                    }
                    json.key("start").number(take.start as f64);
                    json.key("end").number(take.end as f64);
                    json.key("halted").boolean(take.halted.is_some());
                });
            }
        });
    });
    json.finish()
}

pub fn activity(tape: &Tape, take: usize, skip: usize) -> Vec<u8> {
    tape.takes()[take]
        .activity()
        .iter()
        .skip(skip)
        .flat_map(|epoch| {
            let user = epoch.user as u64 * 255 / EPOCH;
            [user as u8, epoch.pages.min(255) as u8]
        })
        .collect()
}

pub fn memory(machine: &Machine, symbols: &Symbols, address: u64, len: usize) -> Vec<u8> {
    let mut bytes = vec![0; len];
    let mapped = machine.peek(address, &mut bytes);
    let mut json = Json::default();
    json.object(|json| {
        json.key("address").hex(address);
        json.key("mapped").number(mapped as f64);
        symbol(json, symbols, address);
        json.key("bytes").array(|json| {
            bytes[..mapped].iter().for_each(|&byte| json.number(byte as f64));
        });
    });
    json.finish()
}
