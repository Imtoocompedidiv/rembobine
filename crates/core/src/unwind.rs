//! Call stacks, from the instruction being executed down to `main`.
//!
//! At an arbitrary instruction a frame may be half built or half undone, and
//! neither the frame pointer nor `ra` can be trusted. So each function is read
//! from its first instruction to the one of interest, following branches, to
//! know where it has put its caller's stack pointer, `s0` and `ra` by then.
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
const T6: usize = 31;

const LONGEST: usize = 64;
/// Functions larger than this many bytes are not read.
const LARGEST: u64 = 1 << 16;

/// `struct pt_regs`: the registers in the order Linux saves them.
mod pt_regs {
    pub const EPC: u64 = 0;
    pub const RA: u64 = 8;
    pub const SP: u64 = 16;
    pub const S0: u64 = 64;
    pub const T6: u64 = 248;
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
    s0: u64,
    /// Unknown for a function that made a call: it saved it before.
    ra: Option<u64>,
    /// Where the kernel's copy routines, in assembly, save `ra`.
    t6: u64,
}

/// Where a function keeps what belongs to its caller, at one instruction.
/// Positions are distances below the stack pointer of the caller.
#[derive(Clone, Copy, Default)]
struct Shape {
    /// The frame pointer, once `s0` is one.
    frame: Option<u64>,
    /// The stack pointer, unless it moved by an amount the code does not say.
    sp: Option<u64>,
    /// The stack slots of the caller's `s0` and `ra`, if they were saved.
    s0: Option<u64>,
    ra: Option<u64>,
    ra_in_t6: bool,
    /// A change of task saves `s0` outside of the stack: a register that
    /// points there and an offset, first as a copy, then as the only place.
    s0_copy: Option<(usize, u64)>,
    s0_only: Option<(usize, u64)>,
}

struct Walker<'a> {
    machine: &'a Machine,
    symbols: &'a Symbols,
}

/// Stack of the hart, innermost frame first.
pub fn call_stack(machine: &Machine, symbols: &Symbols) -> Vec<Frame> {
    Walker { machine, symbols }.walk()
}

impl Shape {
    /// The effect of an instruction that does not jump.
    fn follow(&mut self, insn: Insn) {
        let offset = insn.imm as i64 as u64;
        let below = |position: Option<u64>| position.map(|p| p.wrapping_sub(offset));
        match (insn.op, insn.rd()) {
            (Op::Addi, SP) if insn.rs1() == SP => self.sp = below(self.sp),
            (Op::Addi, SP) if insn.rs1() == S0 => self.sp = below(self.frame),
            // The new task is at the same place in the same function, on
            // another stack. The kernel keeps its `s0` after its `sp`.
            (Op::Ld, SP) => {
                self.sp = Some(0);
                self.s0_only = Some((insn.rs1(), offset + 8));
            }
            (_, SP) => self.sp = None,
            (Op::Addi, S0) if insn.rs1() == SP => self.frame = below(self.sp),
            (Op::Ld, RA) if insn.rs1() == SP && below(self.sp) == self.ra => self.ra = None,
            (Op::Ld, S0) if insn.rs1() == SP && below(self.sp) == self.s0 => {
                (self.s0, self.frame) = (None, None);
            }
            (Op::Ld, S0) if self.s0_only == Some((insn.rs1(), offset)) => self.s0_only = None,
            (_, S0) => {
                self.frame = None;
                self.s0_only = self.s0_only.or(self.s0_copy);
            }
            (Op::Add, T6) if insn.rs1() == 0 && insn.rs2() == RA => self.ra_in_t6 = true,
            (Op::Add, RA) if insn.rs1() == 0 && insn.rs2() == T6 => self.ra_in_t6 = false,
            _ if insn.op == Op::Sd && insn.rs1() == SP => match insn.rs2() {
                RA if self.ra.is_none() => self.ra = below(self.sp),
                S0 if self.s0.is_none() => self.s0 = below(self.sp),
                _ => {}
            },
            _ if insn.op == Op::Sd && insn.rs2() == S0 && self.s0.is_none() => {
                self.s0_copy = Some((insn.rs1(), offset));
            }
            _ => {}
        }
    }
}

impl Walker<'_> {
    fn walk(&self) -> Vec<Frame> {
        let x = &self.machine.state.x;
        let mut at =
            Context { pc: self.machine.state.pc, sp: x[SP], s0: x[S0], ra: Some(x[RA]), t6: x[T6] };
        let mut entered = Entered::Present;
        let mut frames = Vec::new();

        while frames.len() < LONGEST {
            let Some(function) = self.function(at.pc) else {
                // Outside any known code: still worth showing once.
                if entered != Entered::Call {
                    frames.push(Frame { pc: at.pc, sp: at.sp, entered });
                }
                break;
            };
            frames.push(Frame { pc: at.pc, sp: at.sp, entered });

            if matches!(function.name, "handle_exception" | "ret_from_exception") {
                let Some((below, cause)) = self.below_trap(&at) else { break };
                at = below;
                entered = Entered::Trap { handler: self.start_of("handle_exception"), cause };
                continue;
            }
            // Nothing called the first function of a program, whatever `ra` says.
            if matches!(function.name, "_start" | "_start_c") {
                break;
            }
            let Some(caller) = self.caller(&at, &function).filter(|c| c.sp >= at.sp) else { break };
            let Some(call) = self.call_before(caller.pc) else { break };
            at = Context { pc: call, ..caller };
            entered = Entered::Call;
        }
        frames
    }

    fn function(&self, pc: u64) -> Option<Function<'_>> {
        let (_, symbol) = self.symbols.find(pc)?;
        Some(Function { start: symbol.start, size: symbol.size, name: &symbol.name })
    }

    fn start_of(&self, name: &str) -> u64 {
        self.symbols.named(name).map_or(0, |s| s.start)
    }

    fn insn(&self, pc: u64) -> Option<Insn> {
        self.symbols.insn(self.machine, pc)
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

    /// What the caller of a function will find when it returns.
    fn caller(&self, at: &Context, function: &Function) -> Option<Context> {
        let shape = self.shape(at.pc, function)?;
        let sp = match (shape.frame, shape.sp) {
            (Some(frame), _) => at.s0.wrapping_add(frame),
            (None, Some(moved)) => at.sp.wrapping_add(moved),
            (None, None) => return None,
        };
        if sp & 7 != 0 {
            return None;
        }
        let saved = |slot| self.machine.peek_u64(sp.wrapping_sub(slot));
        let ra = if shape.ra_in_t6 { Some(at.t6) } else { at.ra };
        let s0 = match shape.s0_only {
            Some((base, offset)) => {
                self.machine.peek_u64(self.machine.state.x[base].wrapping_add(offset))
            }
            None => shape.s0.map_or(Some(at.s0), saved),
        };
        Some(Context {
            pc: shape.ra.map_or(ra, saved)?,
            sp,
            s0: s0?,
            ra: None,
            t6: at.t6,
        })
    }

    /// Reads the code of a function up to `target`, along every path until one
    /// leads there. They agree, except on `sp` when only some of them allocate
    /// an array; such a function has a frame pointer.
    fn shape(&self, target: u64, function: &Function) -> Option<Shape> {
        let size = function.size.min(LARGEST);
        // One entry per halfword.
        let mut read = vec![false; size as usize / 2];
        let mut paths = vec![(function.start, Shape { sp: Some(0), ..Shape::default() })];
        // Destinations of an indirect jump are not known: when all else is
        // read, what remains is taken for them.
        let mut at_jump = None;
        loop {
            let (mut pc, mut shape) = match (paths.pop(), at_jump) {
                (Some(path), _) => path,
                (None, Some(shape)) => {
                    let unread = read.iter().position(|&read| !read)? as u64 * 2;
                    (function.start + unread, shape)
                }
                (None, None) => return None,
            };
            loop {
                let slot = pc.wrapping_sub(function.start) as usize / 2;
                if read.get(slot) != Some(&false) {
                    break;
                }
                if pc == target {
                    return Some(shape);
                }
                let insn = self.insn(pc)?;
                let next = pc + insn.bytes();
                let end = read.len().min(slot + insn.bytes() as usize / 2);
                read[slot..end].fill(true);
                let destination = pc.wrapping_add(insn.imm as i64 as u64);
                match insn.op {
                    Op::Beq | Op::Bne | Op::Blt | Op::Bge | Op::Bltu | Op::Bgeu => {
                        paths.push((destination, shape));
                    }
                    Op::Jal if insn.rd() != RA => {
                        pc = destination;
                        continue;
                    }
                    Op::Jalr if insn.rd() != RA => {
                        if insn.rs1() != RA {
                            at_jump = Some(shape);
                        }
                        break;
                    }
                    _ => shape.follow(insn),
                }
                pc = next;
            }
        }
    }

    /// The context that a trap interrupted, seen from the entry code of the
    /// kernel, and the cause of the trap.
    fn below_trap(&self, at: &Context) -> Option<(Context, u64)> {
        let state = &self.machine.state;
        let saved = |offset| self.machine.peek_u64(at.sp.wrapping_add(offset));
        // While the entry code runs, some of the registers are saved and some
        // are not, or not any more.
        let partial = at.ra.and_then(|_| self.while_saving(at));
        let (mut context, cause) = match partial {
            Some(context) => (context, state.scause),
            None => {
                let (pc, sp) = (saved(pt_regs::EPC)?, saved(pt_regs::SP)?);
                let (s0, ra) = (saved(pt_regs::S0)?, saved(pt_regs::RA)?);
                let context = Context { pc, sp, s0, ra: Some(ra), t6: saved(pt_regs::T6)? };
                (context, saved(pt_regs::CAUSE)?)
            }
        };
        // Linux moves the return address past an `ecall`.
        let before = context.pc.wrapping_sub(4);
        if cause == cause::ECALL_U && self.insn(before).is_some_and(|i| i.op == Op::Ecall) {
            context.pc = before;
        }
        Some((context, cause))
    }

    /// The interrupted registers while the entry code is saving or restoring
    /// them; `None` when all of them are in memory.
    fn while_saving(&self, at: &Context) -> Option<Context> {
        let state = &self.machine.state;
        let mut trapped = Context { pc: state.sepc, ..*at };
        let exit = self.start_of("ret_from_exception");
        let leaving = at.pc >= exit;
        let mut pc = if leaving { exit } else { self.start_of("handle_exception") };
        // The entry code parks `sp` beside the data of the task, which `tp`
        // points to, while it moves to the stack of the kernel.
        let mut parked = None;
        let mut restored = false;
        while pc < at.pc {
            let insn = self.insn(pc)?;
            let offset = insn.imm as i64 as u64;
            match (insn.op, insn.rd()) {
                (Op::Ld, SP) if leaving => restored = true,
                (Op::Sd, _) if insn.rs1() == TP && insn.rs2() == SP => {
                    parked = Some(state.x[TP].wrapping_add(offset));
                }
                // The last thing to be saved.
                (Op::Sd, _) if insn.rs1() == SP && offset == pt_regs::CAUSE => return None,
                (Op::Ld, SP) => trapped.sp = self.machine.peek_u64(parked?)?,
                (_, S0) if !leaving => {
                    trapped.s0 = self.machine.peek_u64(at.sp.wrapping_add(pt_regs::S0))?;
                }
                _ => {}
            }
            pc += insn.bytes();
        }
        (!leaving || restored).then_some(trapped)
    }
}

struct Function<'a> {
    start: u64,
    size: u64,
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
