//! Architectural state of the hart, control registers and trap entry.

use crate::isa::REGS;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Mode {
    User = 0,
    Supervisor = 1,
    Machine = 3,
}

impl Mode {
    fn from_bits(bits: u64) -> Mode {
        match bits & 3 {
            0 => Mode::User,
            1 => Mode::Supervisor,
            _ => Mode::Machine,
        }
    }
}

/// Why the machine stopped for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Halt {
    PowerOff = 1,
    Reboot = 2,
    /// `wfi` with no interrupt that could ever arrive.
    Asleep = 3,
}

/// A synchronous exception: cause number and trap value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trap {
    pub cause: u64,
    pub value: u64,
}

pub mod cause {
    pub const FETCH_ACCESS: u64 = 1;
    pub const ILLEGAL: u64 = 2;
    pub const BREAKPOINT: u64 = 3;
    pub const LOAD_MISALIGNED: u64 = 4;
    pub const LOAD_ACCESS: u64 = 5;
    pub const STORE_MISALIGNED: u64 = 6;
    pub const STORE_ACCESS: u64 = 7;
    pub const ECALL_U: u64 = 8;
    pub const FETCH_PAGE: u64 = 12;
    pub const LOAD_PAGE: u64 = 13;
    pub const STORE_PAGE: u64 = 15;
    pub const INTERRUPT: u64 = 1 << 63;
}

pub mod status {
    pub const SIE: u64 = 1 << 1;
    pub const MIE: u64 = 1 << 3;
    pub const SPIE: u64 = 1 << 5;
    pub const MPIE: u64 = 1 << 7;
    pub const SPP: u64 = 1 << 8;
    pub const MPP: u64 = 3 << 11;
    pub const MPRV: u64 = 1 << 17;
    pub const SUM: u64 = 1 << 18;
    pub const MXR: u64 = 1 << 19;
    pub const TVM: u64 = 1 << 20;
    pub const TW: u64 = 1 << 21;
    pub const TSR: u64 = 1 << 22;
    /// UXL and SXL read as 64-bit; they cannot be changed.
    pub const XL: u64 = 2 << 32 | 2 << 34;
    pub const WRITABLE: u64 =
        SIE | MIE | SPIE | MPIE | SPP | MPP | MPRV | SUM | MXR | TVM | TW | TSR;
    pub const S_WRITABLE: u64 = SIE | SPIE | SPP | SUM | MXR;
    pub const S_VISIBLE: u64 = S_WRITABLE | 3 << 32;
}

/// Physical page number in `satp` and in page table entries.
pub(crate) const PPN_MASK: u64 = (1 << 44) - 1;

pub const SSIP: u64 = 1 << 1;
pub const STIP: u64 = 1 << 5;
const SEIP: u64 = 1 << 9;
const S_INTERRUPTS: u64 = SSIP | STIP | SEIP;
const M_INTERRUPTS: u64 = 1 << 3 | 1 << 7 | 1 << 11;

/// RV64 with I, M, A, C, S and U.
const MISA: u64 = 2 << 62 | 1 << 8 | 1 << 12 | 1 | 1 << 2 | 1 << 18 | 1 << 20;

/// One tick of `time` every eight steps. With the 10 MHz timebase announced to
/// Linux, the guest believes it runs on an 80 MIPS processor.
pub const STEPS_PER_TICK_LOG2: u32 = 3;
pub const TIMEBASE_HZ: u32 = 10_000_000;

/// Everything about the machine that is not RAM.
///
/// `steps` is the coordinate of the whole project. It grows by one for each
/// instruction executed, each instruction that traps, and each interrupt
/// taken, and names one instant of the machine's life.
#[derive(Clone, Debug)]
pub struct State {
    /// `x0..x31`, then the sink that absorbs writes to `x0`.
    pub x: [u64; REGS],
    pub pc: u64,
    pub mode: Mode,
    pub steps: u64,
    /// Ticks slept in `wfi`, on top of those derived from `steps`.
    pub slept: u64,
    /// Supervisor timer deadline, in ticks (SBI `set_timer`).
    pub deadline: u64,
    pub halted: Option<Halt>,
    /// Physical address reserved by `lr`, or `u64::MAX`.
    pub reservation: u64,
    /// Steps spent in user mode, up to the last mode change.
    pub user_steps: u64,
    pub mode_since: u64,

    pub mstatus: u64,
    pub medeleg: u64,
    pub mideleg: u64,
    pub mie: u64,
    pub mip: u64,
    pub mtvec: u64,
    pub mscratch: u64,
    pub mepc: u64,
    pub mcause: u64,
    pub mtval: u64,
    pub mcounteren: u64,
    pub menvcfg: u64,
    pub cycle_offset: u64,
    pub instret_offset: u64,
    pub stvec: u64,
    pub sscratch: u64,
    pub sepc: u64,
    pub scause: u64,
    pub stval: u64,
    pub scounteren: u64,
    pub senvcfg: u64,
    pub satp: u64,

    /// Console input delivered to the machine and not read yet.
    pub input: VecDeque<u8>,
}

/// What a control register write changes for the interpreter.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    None,
    /// Interrupt enables, address space or data context may have changed.
    Context,
    /// Cached translations are stale.
    Translation,
}

impl State {
    pub fn new(mode: Mode) -> State {
        State {
            x: [0; REGS],
            pc: 0,
            mode,
            steps: 0,
            slept: 0,
            deadline: u64::MAX,
            halted: None,
            reservation: u64::MAX,
            user_steps: 0,
            mode_since: 0,
            mstatus: status::XL,
            medeleg: 0,
            mideleg: 0,
            mie: 0,
            mip: 0,
            mtvec: 0,
            mscratch: 0,
            mepc: 0,
            mcause: 0,
            mtval: 0,
            mcounteren: 0,
            menvcfg: 0,
            cycle_offset: 0,
            instret_offset: 0,
            stvec: 0,
            sscratch: 0,
            sepc: 0,
            scause: 0,
            stval: 0,
            scounteren: 0,
            senvcfg: 0,
            satp: 0,
            input: VecDeque::new(),
        }
    }

    /// The `time` register: a function of `steps` and of the sleeps so far.
    #[inline]
    pub fn ticks(&self) -> u64 {
        (self.steps >> STEPS_PER_TICK_LOG2) + self.slept
    }

    /// First step at which the supervisor timer is pending.
    pub fn deadline_step(&self) -> u64 {
        match self.deadline.checked_sub(self.slept) {
            Some(tick) if tick <= u64::MAX >> STEPS_PER_TICK_LOG2 => tick << STEPS_PER_TICK_LOG2,
            Some(_) => u64::MAX,
            None => 0,
        }
    }

    /// Steps spent in user mode since power-on.
    pub fn user_steps_now(&self) -> u64 {
        let running = if self.mode == Mode::User { self.steps - self.mode_since } else { 0 };
        self.user_steps + running
    }

    pub(crate) fn set_mode(&mut self, mode: Mode) {
        self.user_steps = self.user_steps_now();
        self.mode_since = self.steps;
        self.mode = mode;
    }

    pub fn pending(&self) -> u64 {
        let timer = if self.ticks() >= self.deadline { STIP } else { 0 };
        self.mip | timer
    }

    /// The interrupt to take before the next instruction, if any.
    pub(crate) fn interrupt(&self) -> Option<u64> {
        let ready = self.pending() & self.mie;
        if ready == 0 {
            return None;
        }
        let m_enabled = self.mode < Mode::Machine || self.mstatus & status::MIE != 0;
        let s_enabled = self.mode < Mode::Supervisor
            || self.mode == Mode::Supervisor && self.mstatus & status::SIE != 0;
        let to_m = if m_enabled { ready & !self.mideleg } else { 0 };
        let to_s = if s_enabled { ready & self.mideleg } else { 0 };
        let set = if to_m != 0 { to_m } else { to_s };
        // Priority order fixed by the privileged specification.
        [11, 3, 7, 9, 1, 5].into_iter().find(|bit| set >> bit & 1 != 0)
    }

    /// Enters the trap handler. `pc` is the address of the instruction that
    /// trapped, or the one an interrupt displaced.
    pub(crate) fn enter_trap(&mut self, cause: u64, value: u64) {
        use status::*;
        let interrupt = cause & cause::INTERRUPT != 0;
        let delegated = if interrupt { self.mideleg } else { self.medeleg };
        let to_s = self.mode < Mode::Machine && delegated >> (cause & 63) & 1 != 0;
        let from = self.mode as u64;
        let vector;
        if to_s {
            self.sepc = self.pc;
            self.scause = cause;
            self.stval = value;
            let spie = if self.mstatus & SIE != 0 { SPIE } else { 0 };
            let spp = if from != 0 { SPP } else { 0 };
            self.mstatus = self.mstatus & !(SIE | SPIE | SPP) | spie | spp;
            vector = self.stvec;
            self.set_mode(Mode::Supervisor);
        } else {
            self.mepc = self.pc;
            self.mcause = cause;
            self.mtval = value;
            let mpie = if self.mstatus & MIE != 0 { MPIE } else { 0 };
            self.mstatus = self.mstatus & !(MIE | MPIE | MPP) | mpie | from << 11;
            vector = self.mtvec;
            self.set_mode(Mode::Machine);
        }
        let offset = if vector & 1 != 0 && interrupt { (cause & 63) * 4 } else { 0 };
        self.pc = (vector & !3) + offset;
        // A trapped instruction does not retire.
        self.instret_offset = self.instret_offset.wrapping_sub(1);
    }

    pub(crate) fn mret(&mut self) {
        use status::*;
        let back = Mode::from_bits(self.mstatus >> 11);
        let mie = if self.mstatus & MPIE != 0 { MIE } else { 0 };
        self.mstatus = self.mstatus & !(MIE | MPP) | mie | MPIE;
        if back != Mode::Machine {
            self.mstatus &= !MPRV;
        }
        self.pc = self.mepc;
        self.set_mode(back);
    }

    pub(crate) fn sret(&mut self) {
        use status::*;
        let back = if self.mstatus & SPP != 0 { Mode::Supervisor } else { Mode::User };
        let sie = if self.mstatus & SPIE != 0 { SIE } else { 0 };
        self.mstatus = self.mstatus & !(SIE | SPP | MPRV) | sie | SPIE;
        self.pc = self.sepc;
        self.set_mode(back);
    }

    /// Mode used for loads and stores, which `mstatus.MPRV` can lower.
    pub(crate) fn data_mode(&self) -> Mode {
        if self.mstatus & status::MPRV != 0 {
            Mode::from_bits(self.mstatus >> 11)
        } else {
            self.mode
        }
    }

    fn counter_allowed(&self, csr: u32) -> bool {
        let bit = 1u64 << (csr & 31);
        match self.mode {
            Mode::Machine => true,
            Mode::Supervisor => self.mcounteren & bit != 0,
            Mode::User => self.mcounteren & self.scounteren & bit != 0,
        }
    }

    /// Reads a control register; `None` raises an illegal instruction.
    pub fn read_csr(&self, csr: u32) -> Option<u64> {
        if csr >> 8 & 3 > self.mode as u32 {
            return None;
        }
        Some(match csr {
            0xc00 if self.counter_allowed(csr) => self.steps.wrapping_add(self.cycle_offset),
            0xc01 if self.counter_allowed(csr) => self.ticks(),
            0xc02 if self.counter_allowed(csr) => self.steps.wrapping_add(self.instret_offset),
            0xc03..=0xc1f if self.counter_allowed(csr) => 0,

            0x100 => self.mstatus & status::S_VISIBLE,
            0x104 => self.mie & self.mideleg,
            0x105 => self.stvec,
            0x106 => self.scounteren,
            0x10a => self.senvcfg,
            0x140 => self.sscratch,
            0x141 => self.sepc,
            0x142 => self.scause,
            0x143 => self.stval,
            0x144 => self.pending() & self.mideleg,
            0x180 if self.mode == Mode::Supervisor && self.mstatus & status::TVM != 0 => {
                return None
            }
            0x180 => self.satp,

            0x300 => self.mstatus,
            0x301 => MISA,
            0x302 => self.medeleg,
            0x303 => self.mideleg,
            0x304 => self.mie,
            0x305 => self.mtvec,
            0x306 => self.mcounteren,
            0x30a => self.menvcfg,
            0x320 | 0x323..=0x33f => 0,
            0x340 => self.mscratch,
            0x341 => self.mepc,
            0x342 => self.mcause,
            0x343 => self.mtval,
            0x344 => self.pending(),
            // No debug trigger can be selected.
            0x7a0..=0x7a3 => 0,
            0xb00 => self.steps.wrapping_add(self.cycle_offset),
            0xb02 => self.steps.wrapping_add(self.instret_offset),
            0xb03..=0xb1f => 0,
            0xf11..=0xf15 => 0,
            _ => return None,
        })
    }

    /// Writes a control register, keeping only legal field values.
    pub(crate) fn write_csr(&mut self, csr: u32, v: u64) -> Option<Effect> {
        if csr >> 10 == 3 || csr >> 8 & 3 > self.mode as u32 {
            return None;
        }
        let merge = |old: u64, mask: u64| old & !mask | v & mask;
        let mut effect = Effect::None;
        match csr {
            0x100 => effect = self.write_status(merge(self.mstatus, status::S_WRITABLE)),
            0x104 => {
                self.mie = merge(self.mie, self.mideleg & S_INTERRUPTS);
                effect = Effect::Context;
            }
            0x105 => self.stvec = v & !2,
            0x106 => self.scounteren = v & 7,
            0x10a => self.senvcfg = v & 1,
            0x140 => self.sscratch = v,
            0x141 => self.sepc = v & !1,
            0x142 => self.scause = v,
            0x143 => self.stval = v,
            0x144 => {
                self.mip = merge(self.mip, self.mideleg & SSIP);
                effect = Effect::Context;
            }
            0x180 if self.mode == Mode::Supervisor && self.mstatus & status::TVM != 0 => {
                return None
            }
            // Bare and Sv39 only; other modes leave the register unchanged.
            // Address-space identifiers are not implemented.
            0x180 => {
                if matches!(v >> 60, 0 | 8) {
                    self.satp = v & (0xf << 60 | PPN_MASK);
                    effect = Effect::Translation;
                }
            }

            0x300 => effect = self.write_status(merge(self.mstatus, status::WRITABLE)),
            0x301 | 0x320 | 0x323..=0x33f | 0x7a0..=0x7a3 => {}
            0x302 => self.medeleg = v & 0xb3ff,
            0x303 => self.mideleg = v & S_INTERRUPTS,
            0x304 => {
                self.mie = v & (S_INTERRUPTS | M_INTERRUPTS);
                effect = Effect::Context;
            }
            0x305 => self.mtvec = v & !2,
            0x306 => self.mcounteren = v & 7,
            0x30a => self.menvcfg = v & 1,
            0x340 => self.mscratch = v,
            0x341 => self.mepc = v & !1,
            0x342 => self.mcause = v,
            0x343 => self.mtval = v,
            0x344 => {
                self.mip = merge(self.mip, S_INTERRUPTS);
                effect = Effect::Context;
            }
            // The next instruction reads the value just written.
            0xb00 => self.cycle_offset = v.wrapping_sub(self.steps + 1),
            0xb02 => self.instret_offset = v.wrapping_sub(self.steps + 1),
            0xb03..=0xb1f => {}
            _ => return None,
        }
        Some(effect)
    }

    fn write_status(&mut self, mut v: u64) -> Effect {
        if v & status::MPP == 2 << 11 {
            v &= !status::MPP;
        }
        let changed = self.mstatus ^ v;
        self.mstatus = v;
        if changed & status::MXR != 0 {
            Effect::Translation
        } else if changed & !(status::SPIE | status::SPP | status::MPIE) != 0 {
            Effect::Context
        } else {
            Effect::None
        }
    }

    /// Equality of everything the guest can see.
    pub(crate) fn same_as(&self, other: &State) -> bool {
        let words = |state: &State| {
            let mut words = Vec::with_capacity(80);
            state.for_each_word(|v| words.push(v));
            words
        };
        words(self) == words(other)
    }

    /// Feeds every field to a hash, in a fixed order.
    pub(crate) fn for_each_word(&self, mut f: impl FnMut(u64)) {
        // Destructured so that a new field cannot be forgotten.
        let State {
            x,
            pc,
            mode,
            steps,
            slept,
            deadline,
            halted,
            reservation,
            user_steps,
            mode_since,
            mstatus,
            medeleg,
            mideleg,
            mie,
            mip,
            mtvec,
            mscratch,
            mepc,
            mcause,
            mtval,
            mcounteren,
            menvcfg,
            cycle_offset,
            instret_offset,
            stvec,
            sscratch,
            sepc,
            scause,
            stval,
            scounteren,
            senvcfg,
            satp,
            input,
        } = self;
        // The sink holds whatever was last discarded; it is not state.
        x[..32].iter().for_each(|&v| f(v));
        for v in [
            *pc,
            *mode as u64,
            *steps,
            *slept,
            *deadline,
            halted.map_or(0, |h| h as u64),
            *reservation,
            *user_steps,
            *mode_since,
            *mstatus,
            *medeleg,
            *mideleg,
            *mie,
            *mip,
            *mtvec,
            *mscratch,
            *mepc,
            *mcause,
            *mtval,
            *mcounteren,
            *menvcfg,
            *cycle_offset,
            *instret_offset,
            *stvec,
            *sscratch,
            *sepc,
            *scause,
            *stval,
            *scounteren,
            *senvcfg,
            *satp,
            input.len() as u64,
        ] {
            f(v);
        }
        input.iter().for_each(|&b| f(b as u64));
    }
}
