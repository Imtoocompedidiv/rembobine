//! The interface between the machine and its page.
//!
//! One tape lives in the module. Numbers cross as `f64`, which holds step
//! counts exactly up to 2^53. Anything longer is written to a buffer that
//! JavaScript reads at `result_ptr`: raw bytes, or JSON for descriptions. All
//! 64-bit values in JSON are hexadecimal strings.

// Exports are called from a single thread, the worker that owns the module.
#![allow(static_mut_refs)]

mod describe;
mod json;

use json::Json;
use rembobine::symbols::Symbols;
use rembobine::{
    Breakpoints, Halt, Linux, Machine, Progress, Query, Search, Stop, Tape, Typed, COMMAND_LINE,
    RAM_BYTES,
};

struct Session {
    tape: Tape,
    symbols: Symbols,
    search: Option<Search>,
    breakpoints: Vec<u64>,
}

static mut SESSION: Option<Session> = None;
static mut RESULT: Vec<u8> = Vec::new();

fn session() -> &'static mut Session {
    // SAFETY: the module has one thread and no export keeps the reference
    // after it returns.
    unsafe { SESSION.as_mut().expect("the machine has been started") }
}

fn answer(bytes: Vec<u8>) -> usize {
    // SAFETY: as above.
    unsafe {
        RESULT = bytes;
        RESULT.len()
    }
}

/// SAFETY: `ptr` and `len` must describe memory obtained from `allocate`.
unsafe fn argument<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    std::slice::from_raw_parts(ptr, len)
}

#[no_mangle]
pub extern "C" fn allocate(len: usize) -> *mut u8 {
    Box::leak(vec![0u8; len].into_boxed_slice()).as_mut_ptr()
}

/// # Safety
/// `ptr` and `len` must come from one call of `allocate`.
#[no_mangle]
pub unsafe extern "C" fn release(ptr: *mut u8, len: usize) {
    drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)));
}

#[no_mangle]
pub extern "C" fn result_ptr() -> *const u8 {
    // SAFETY: single thread.
    unsafe { RESULT.as_ptr() }
}

/// Loads the guest. The three files stay the caller's to release. Returns 0,
/// or 1 if the kernel cannot be loaded and 2 if the symbols cannot be read.
///
/// # Safety
/// The pointers must come from `allocate`, with these lengths.
#[no_mangle]
pub unsafe extern "C" fn start(
    image: *const u8,
    image_len: usize,
    initramfs: *const u8,
    initramfs_len: usize,
    symbols: *const u8,
    symbols_len: usize,
    budget: usize,
) -> u32 {
    let Some(mut symbols) = Symbols::parse(argument(symbols, symbols_len)) else { return 2 };
    symbols.read_code(argument(initramfs, initramfs_len));
    let boot = Linux {
        image: argument(image, image_len),
        initramfs: argument(initramfs, initramfs_len),
        command_line: COMMAND_LINE,
        ram_bytes: RAM_BYTES,
    };
    // The memory of a previous machine goes first.
    SESSION = None;
    let Ok(machine) = Machine::linux(&boot) else { return 1 };
    let tape = Tape::new(machine, budget);
    SESSION = Some(Session { tape, symbols, search: None, breakpoints: Vec::new() });
    0
}

fn stop_code(stop: Stop) -> u32 {
    match stop {
        Stop::Target => 0,
        Stop::Slept => 1,
        Stop::Observer => 2,
        Stop::Halted(Halt::PowerOff) => 3,
        Stop::Halted(Halt::Reboot) => 4,
        Stop::Halted(Halt::Asleep) => 5,
    }
}

/// Runs forward to `target`. With `live`, returns at each sleep so that the
/// page can keep the guest's clock in step with the visitor's.
#[no_mangle]
pub extern "C" fn run(target: f64, live: u32) -> u32 {
    stop_code(session().tape.run(target as u64, live != 0))
}

/// Like `run`, but stops before any breakpoint.
#[no_mangle]
pub extern "C" fn run_to_breakpoint(target: f64, live: u32) -> u32 {
    let Session { tape, breakpoints, .. } = session();
    stop_code(tape.run_observed(target as u64, live != 0, &mut Breakpoints(breakpoints)))
}

/// Adds or removes a breakpoint; returns how many are set.
#[no_mangle]
pub extern "C" fn toggle_breakpoint(pc: u64) -> usize {
    let breakpoints = &mut session().breakpoints;
    match breakpoints.iter().position(|&b| b == pc) {
        Some(index) => drop(breakpoints.remove(index)),
        None => breakpoints.push(pc),
    }
    breakpoints.len()
}

#[no_mangle]
pub extern "C" fn clear_breakpoints() {
    session().breakpoints.clear();
}

#[no_mangle]
pub extern "C" fn step() -> f64 {
    session().tape.step() as f64
}

#[no_mangle]
pub extern "C" fn end() -> f64 {
    session().tape.end() as f64
}

/// Number of the current take.
#[no_mangle]
pub extern "C" fn current() -> usize {
    session().tape.current()
}

#[no_mangle]
pub extern "C" fn halted() -> u32 {
    session().tape.machine().state.halted.is_some() as u32
}

/// The guest's clock, in milliseconds since power-on.
#[no_mangle]
pub extern "C" fn clock() -> f64 {
    session().tape.machine().state.ticks() as f64 / 1e4
}

#[no_mangle]
pub extern "C" fn input_waiting() -> u32 {
    session().tape.is_input_waiting() as u32
}

/// Types characters at the present step; returns 1 if that started a take.
///
/// # Safety
/// `ptr` must come from `allocate(len)`.
#[no_mangle]
pub unsafe extern "C" fn type_bytes(ptr: *const u8, len: usize) -> u32 {
    session().tape.type_bytes(argument(ptr, len)) as u32
}

/// Moves to the last snapshot at or before `step`, unless the machine is
/// already closer; `run` covers the rest.
#[no_mangle]
pub extern "C" fn seek(step: f64) {
    session().tape.seek(step as u64);
}

#[no_mangle]
pub extern "C" fn seek_take(take: usize, step: f64) {
    session().tape.seek_take(take, step as u64);
}

#[no_mangle]
pub extern "C" fn sent_before() -> usize {
    session().tape.sent_before()
}

/// Characters sent along the current take from the `skip`-th on. Returns
/// their number; the result holds the steps as `f64`, then the bytes.
#[no_mangle]
pub extern "C" fn sent(skip: usize) -> usize {
    let tape = &session().tape;
    let sent: Vec<_> = tape.sent_from(tape.current(), skip).collect();
    let mut out: Vec<u8> = sent.iter().flat_map(|s| (s.step as f64).to_le_bytes()).collect();
    out.extend(sent.iter().map(|s| s.byte));
    answer(out);
    sent.len()
}

/// Every character typed along the current take, laid out like `sent`.
#[no_mangle]
pub extern "C" fn typed() -> usize {
    let tape = &session().tape;
    let typed: Vec<_> = tape.typed(tape.current()).collect();
    let mut out: Vec<u8> = typed.iter().flat_map(|t| (t.step as f64).to_le_bytes()).collect();
    out.extend(typed.iter().map(|t| t.byte));
    answer(out);
    typed.len()
}

/// Gives a machine that has not started the characters of another session, in
/// the layout of `typed`.
///
/// # Safety
/// `ptr` must come from `allocate(count * 9)`.
#[no_mangle]
pub unsafe extern "C" fn follow(ptr: *const u8, count: usize) {
    let bytes = argument(ptr, count * 9);
    let (steps, keys) = bytes.split_at(count * 8);
    let script: Vec<Typed> = steps
        .chunks_exact(8)
        .zip(keys)
        .map(|(step, &byte)| {
            let step = f64::from_le_bytes(step.try_into().expect("8 bytes")) as u64;
            Typed { step, byte }
        })
        .collect();
    session().tape.follow(&script);
}

/// Digest of the whole machine, as 16 hexadecimal digits.
#[no_mangle]
pub extern "C" fn digest() -> usize {
    answer(format!("{:016x}", session().tape.machine().digest()).into_bytes())
}

/// Describes the present instant: registers, code, call stack, process.
#[no_mangle]
pub extern "C" fn instant() -> usize {
    let Session { tape, symbols, breakpoints, .. } = session();
    answer(describe::instant(tape, symbols, breakpoints))
}

/// Describes the takes and the state of the recording.
#[no_mangle]
pub extern "C" fn takes() -> usize {
    answer(describe::takes(&session().tape))
}

/// Activity of a take, from epoch `skip` of its own on: for each epoch the
/// share of user mode and the pages written, as two bytes.
#[no_mangle]
pub extern "C" fn activity(take: usize, skip: usize) -> usize {
    answer(describe::activity(&session().tape, take, skip))
}

/// Describes `len` bytes of guest memory at a virtual address. (The module
/// already exports its own memory under the name `memory`.)
#[no_mangle]
pub extern "C" fn guest_memory(address: u64, len: usize) -> usize {
    let Session { tape, symbols, .. } = session();
    answer(describe::memory(tape.machine(), symbols, address, len.min(4096)))
}

/// Lists symbols whose name contains the text.
///
/// # Safety
/// `ptr` must come from `allocate(len)`.
#[no_mangle]
pub unsafe extern "C" fn find_symbols(ptr: *const u8, len: usize) -> usize {
    let part = std::str::from_utf8(argument(ptr, len)).unwrap_or_default();
    let mut json = Json::default();
    json.array(|json| {
        for symbol in session().symbols.matching(part).into_iter().take(12) {
            json.object(|json| {
                json.key("name").text(&symbol.name);
                json.key("address").hex(symbol.start);
                json.key("size").number(symbol.size as f64);
            });
        }
    });
    answer(json.finish())
}

/// Starts a search into the past. Returns 0 if there is nothing to look for:
/// the address of a write is not mapped at this instant.
///
/// - kind 0: last write to the byte at virtual address `a`
/// - kind 1: last execution of the instruction at `a`, with stack pointer `b`
///   unless it is 0
/// - kind 2: last instruction that set register `a`
/// - kind 3: last time any breakpoint was reached
#[no_mangle]
pub extern "C" fn search(kind: u32, a: u64, b: u64) -> u32 {
    let session = session();
    let query = match kind {
        0 => match session.tape.machine().peek_address(a) {
            Some(pa) if session.tape.machine().ram().offset(pa, 1).is_some() => {
                Query::Write { pa, len: 1 }
            }
            _ => return 0,
        },
        1 => Query::Execute { any_of: vec![a], sp: (b != 0).then_some(b) },
        2 => Query::Register { index: a as usize & 31 },
        _ => Query::Execute { any_of: session.breakpoints.clone(), sp: None },
    };
    session.search = Some(session.tape.search(query));
    1
}

/// Examines one interval of the past. Returns the step found, -1 if there is
/// none since power-on, -2 if the search must go on.
#[no_mangle]
pub extern "C" fn search_step() -> f64 {
    let Session { tape, search, .. } = session();
    let Some(search) = search else { return -1.0 };
    match tape.search_step(search) {
        Progress::Searching(_) => -2.0,
        Progress::Found(step) => step as f64,
        Progress::Absent => -1.0,
    }
}
