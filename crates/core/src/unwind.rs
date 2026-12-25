//! Call stacks, from the instruction being executed down to `main`.
//!
//! Every program of the guest is compiled with frame pointers, so a frame that
//! has made a call is found by following `s0`. The innermost function needs
//! more care: at an arbitrary instruction its frame may be half built or half
//! undone. Its code is read to know which case applies.
//!
//! The walk crosses from the kernel into the program it serves through the
//! registers that the trap handler saved.

use crate::hart::{cause, Mode};
use crate::isa::{Insn, Op};
use crate::machine::Machine;
use crate::symbols::{Active, Symbols};

const RA: usize = 1;
const SP: usize = 2;
const TP: usize = 4;
const S0: usize = 8;

const LONGEST: usize = 64;
/// Instructions examined at the start of a function, and before its end.
const PROLOGUE: usize = 48;
const EPILOGUE: usize = 24;

/// `struct pt_regs`: the registers in the order Linux saves them.
mod pt_regs {
    pub const EPC: u64 = 0;
    pub const RA: u64 = 8;
    pub const SP: u64 = 16;
    pub const S0: u64 = 64;
    pub const CAUSE: u64 = 272;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entered {
    /// The innermost frame.
    Present,
    /// It called the frame above from this address.
    Call,
    /// It was interrupted, or trapped, and the kernel took over at `handler`.
    Trap { handler: u64, cause: u64 },
}

/// One activation of a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The present instruction, or the one that led to the frame above.
    pub pc: u64,
    pub sp: u64,
    pub entered: Entered,
}

/// Registers the walk depends on.
#[derive(Clone, Copy)]
struct Context {
    pc: u64,
    sp: u64,
    fp: u64,
    ra: u64,
}

struct Walker<'a> {
    machine: &'a Machine,
    symbols: &'a Symbols,
}

/// Stack of the hart, innermost frame first.
pub fn call_stack(machine: &Machine, symbols: &Symbols) -> Vec<Frame> {
    Walker { machine, symbols }.walk()
}

impl Walker<'_> {
    fn walk(&self) -> Vec<Frame> {
        let x = &self.machine.state.x;
        let mut at = Context { pc: self.machine.state.pc, sp: x[SP], fp: x[S0], ra: x[RA] };
        let mut entered = Entered::Present;
        let mut frames = Vec::new();
        // Whether `at` holds the registers as the function sees them now, and
        // not just the pc, sp and fp of a caller.
        let mut complete = true;

        while frames.len() < LONGEST {
            let Some(function) = self.function(at.pc) else {
                // Outside any known code: still worth showing once.
                if complete {
                    frames.push(Frame { pc: at.pc, sp: at.sp, entered });
                }
                break;
            };
            frames.push(Frame { pc: at.pc, sp: at.sp, entered });

            if matches!(function.name, "handle_exception" | "ret_from_exception") {
                let Some((below, cause)) = self.below_trap(&at, complete) else { break };
                at = below;
                entered = Entered::Trap { handler: self.start_of("handle_exception"), cause };
                complete = true;
                continue;
            }

            let caller = if complete {
                self.leave_innermost(&at, function.start)
            } else {
                self.follow_frame_pointer(&at)
            };
            // Nothing called the first function of a program, whatever `ra` says.
            if matches!(function.name, "_start" | "_start_c") {
                break;
            }
            let Some(caller) = caller.filter(|c| c.pc != 0 && c.sp >= at.sp) else { break };
            let Some(call) = self.call_before(caller.pc) else { break };
            at = Context { pc: call, ..caller };
            entered = Entered::Call;
            complete = false;
        }
        frames
    }

    fn function(&self, pc: u64) -> Option<Function<'_>> {
        let (_, symbol) = self.symbols.find(pc)?;
        Some(Function { start: symbol.start, name: &symbol.name })
    }

    fn start_of(&self, name: &str) -> u64 {
        self.symbols.named(name).map_or(0, |s| s.start)
    }

    fn insn(&self, pc: u64) -> Option<Insn> {
        self.machine.peek_insn(pc).map(|(_, insn)| insn)
    }

    /// Address of the call instruction that returns to `ra`.
    fn call_before(&self, ra: u64) -> Option<u64> {
        [4, 2].into_iter().map(|size| ra.wrapping_sub(size)).find(|&at| {
            self.insn(at).is_some_and(|insn| {
                matches!(insn.op, Op::Jal | Op::Jalr)
                    && insn.rd() == RA
                    && at.wrapping_add(insn.bytes()) == ra
            })
        })
    }

    /// The caller, when this function made a call and so has a full frame.
    fn follow_frame_pointer(&self, at: &Context) -> Option<Context> {
        if at.fp & 7 != 0 || at.fp < at.sp {
            return None;
        }
        Some(Context {
            pc: self.machine.peek_u64(at.fp.wrapping_sub(8))?,
            sp: at.fp,
            fp: self.machine.peek_u64(at.fp.wrapping_sub(16))?,
            ra: 0,
        })
    }

    /// The caller of a function stopped at an arbitrary instruction.
    fn leave_innermost(&self, at: &Context, start: u64) -> Option<Context> {
        if let Some(caller) = self.finish_epilogue(at) {
            return Some(caller);
        }
        // What of the prologue has run: how far the stack pointer moved,
        // whether ra was saved, whether s0 was set.
        let (mut pc, mut moved, mut ra_saved, mut fp_set) = (start, 0i64, false, false);
        for _ in 0..PROLOGUE {
            if pc >= at.pc {
                break;
            }
            let insn = self.insn(pc)?;
            match insn.op {
                Op::Addi if insn.rd() == SP && insn.rs1() == SP => moved -= insn.imm as i64,
                Op::Sd if insn.rs1() == SP && insn.rs2() == RA => ra_saved = true,
                Op::Addi if insn.rd() == S0 && insn.rs1() == SP => fp_set = true,
                // The compiler mixes the first lines of the function with its
                // prologue, but not past a jump.
                Op::Jal | Op::Jalr | Op::Beq | Op::Bne => break,
                Op::Blt | Op::Bge | Op::Bltu | Op::Bgeu => break,
                _ => {}
            }
            pc += insn.bytes();
        }
        if !fp_set {
            // The caller's s0 and ra are still in their registers.
            let sp = at.sp.wrapping_add(moved as u64);
            return Some(Context { pc: at.ra, sp, fp: at.fp, ra: 0 });
        }
        if ra_saved {
            return self.follow_frame_pointer(at);
        }
        // A function that calls nothing keeps ra and only saves s0.
        let fp = self.machine.peek_u64(at.fp.wrapping_sub(8))?;
        Some(Context { pc: at.ra, sp: at.fp, fp, ra: 0 })
    }

    /// If only the end of the function remains before `ret`, runs it in mind.
    fn finish_epilogue(&self, at: &Context) -> Option<Context> {
        let mut now = *at;
        for _ in 0..EPILOGUE {
            let insn = self.insn(now.pc)?;
            now.pc += insn.bytes();
            match insn.op {
                Op::Ld if insn.rs1() == SP && insn.rd() != SP => {
                    let value =
                        self.machine.peek_u64(now.sp.wrapping_add(insn.imm as i64 as u64))?;
                    match insn.rd() {
                        RA => now.ra = value,
                        S0 => now.fp = value,
                        _ => {}
                    }
                }
                Op::Addi if insn.rd() == SP && insn.rs1() == SP && insn.imm > 0 => {
                    now.sp = now.sp.wrapping_add(insn.imm as u64);
                }
                Op::Addi | Op::Add | Op::Addiw if !matches!(insn.rd(), SP | S0 | RA) => {}
                Op::Jalr if insn.rs1() == RA && insn.rd() != RA && insn.imm == 0 => {
                    return Some(Context { pc: now.ra, sp: now.sp, fp: now.fp, ra: 0 });
                }
                _ => return None,
            }
        }
        None
    }

    /// The context that a trap interrupted, seen from the entry code, and the
    /// cause of the trap.
    fn below_trap(&self, at: &Context, innermost: bool) -> Option<(Context, u64)> {
        let state = &self.machine.state;
        let read = |offset| self.machine.peek_u64(at.sp.wrapping_add(offset));
        // While the entry code itself runs, the saved registers may not be
        // complete, or already be consumed; the real ones then still hold.
        if innermost && !self.saved_registers_in_use(at) {
            let sp = self.trapped_sp(at);
            return Some((Context { pc: state.sepc, sp, fp: at.fp, ra: at.ra }, state.scause));
        }
        let mut pc = read(pt_regs::EPC)?;
        let cause = read(pt_regs::CAUSE)?;
        if cause == cause::ECALL_U {
            // Linux already moved the return address past the `ecall`.
            let before = pc.wrapping_sub(4);
            if self.insn(before).is_some_and(|insn| insn.op == Op::Ecall) {
                pc = before;
            }
        }
        let (sp, fp) = (read(pt_regs::SP)?, read(pt_regs::S0)?);
        Some((Context { pc, sp, fp, ra: read(pt_regs::RA)? }, cause))
    }

    /// Whether the innermost frame, in the trap entry or exit code, is at a
    /// point where the interrupted registers are in memory: after `s0` was
    /// reused on the way in, before `sp` is restored on the way out.
    fn saved_registers_in_use(&self, at: &Context) -> bool {
        let entry = self.start_of("handle_exception");
        let exit = self.start_of("ret_from_exception");
        let mut pc = if at.pc >= exit { exit } else { entry };
        let mut saved = at.pc >= exit;
        while pc < at.pc {
            let Some(insn) = self.insn(pc) else { return false };
            match insn.op {
                Op::Ld if insn.rd() == S0 => saved = true,
                Op::Ld if insn.rd() == SP && insn.rs1() == SP => saved = false,
                _ => {}
            }
            pc += insn.bytes();
        }
        saved
    }

    /// Stack pointer of the interrupted context, before it is with the other
    /// saved registers. The entry code parks it next to the task's data while
    /// it switches to the kernel stack.
    fn trapped_sp(&self, at: &Context) -> u64 {
        let mut pc = self.start_of("handle_exception");
        let (mut parked, mut switched) = (None, false);
        while pc < at.pc {
            let Some(insn) = self.insn(pc) else { break };
            match insn.op {
                Op::Sd if insn.rs2() == SP && insn.rs1() == TP => {
                    parked = Some(self.machine.state.x[TP].wrapping_add(insn.imm as i64 as u64));
                    switched = false;
                }
                Op::Ld if insn.rd() == SP && insn.rs1() == TP => switched = true,
                Op::Sret => return at.sp,
                _ => {}
            }
            pc += insn.bytes();
        }
        let value = parked.filter(|_| switched).and_then(|address| self.machine.peek_u64(address));
        value.unwrap_or(at.sp)
    }
}

struct Function<'a> {
    start: u64,
    name: &'a str,
}

/// The process running on the hart, as Linux knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    pub name: String,
}

/// Reads the current `task_struct`. `None` before Linux has set one up.
pub fn current_process(machine: &Machine, symbols: &Symbols) -> Option<Process> {
    let state = &machine.state;
    let kernel = |address: u64| (address as i64) < 0;
    // In the kernel `tp` holds the task; the entry code swaps it with the one
    // of the program through `sscratch`.
    let task = [state.x[TP], state.sscratch].into_iter().find(|&t| kernel(t))?;
    if state.mode == Mode::Machine {
        return None;
    }
    let mut pid = [0; 4];
    let mut name = [0; 16];
    let pid_at = task.wrapping_add(symbols.offset("task_struct.pid")?);
    let name_at = task.wrapping_add(symbols.offset("task_struct.comm")?);
    if machine.peek(pid_at, &mut pid) != 4 || machine.peek(name_at, &mut name) != 16 {
        return None;
    }
    let len = name.iter().position(|&b| b == 0)?;
    let name = String::from_utf8_lossy(&name[..len]).into_owned();
    Some(Process { pid: u32::from_le_bytes(pid), name })
}

/// Names for a frame, innermost inlined call first.
pub fn names<'a>(symbols: &'a Symbols, frame: &Frame) -> Vec<Active<'a>> {
    symbols.find(frame.pc).map(|(program, _)| program.active(frame.pc)).unwrap_or_default()
}
