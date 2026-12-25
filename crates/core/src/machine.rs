//! The machine: one hart, RAM, and a small firmware.

use crate::code::{blank_slots, CodeCache, Slots};
use crate::exec::{Exit, Nobody, Observer};
use crate::hart::{cause, status, Halt, Mode, State, STIP};
use crate::isa::{decode, Insn};
use crate::mmu::{Tlb, EPOCH};
use crate::ram::{Ram, PAGE_SIZE, RAM_BASE};

/// A character the machine sent to its console, and the step that sent it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sent {
    pub step: u64,
    pub byte: u8,
}

/// Physical range whose writes are being recorded.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Watch {
    pub pa: u64,
    pub len: u64,
    /// Last step that wrote into the range.
    pub last: Option<u64>,
}

/// Why [`Machine::run`] returned.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    /// The target step was reached.
    Target,
    /// The hart slept until its next timer. Only when asked to report it.
    Slept,
    Halted(Halt),
    /// The observer asked to stop.
    Observer,
}

pub struct Machine {
    pub state: State,
    pub(crate) ram: Ram,
    pub(crate) tlb: Tlb,
    pub(crate) code: CodeCache,
    pub(crate) scratch: Box<Slots>,
    /// Answer supervisor `ecall`s here instead of trapping to machine mode.
    pub(crate) firmware: bool,
    pub(crate) watch: Option<Watch>,
    pub(crate) sent: Vec<Sent>,
    /// Distinct pages written in the present epoch, for the drawing of the
    /// tape, and for each page the last epoch where it was counted (from 1).
    /// Not part of the machine.
    pub(crate) pages_written: u32,
    counted_in: Vec<u32>,
}

impl Machine {
    /// A bare machine in machine mode, without firmware.
    pub fn bare(ram_bytes: usize) -> Machine {
        let ram = Ram::new(ram_bytes);
        Machine {
            state: State::new(Mode::Machine),
            tlb: Tlb::new(),
            code: CodeCache::new(ram.pages()),
            scratch: blank_slots(),
            firmware: false,
            watch: None,
            sent: Vec::new(),
            pages_written: 0,
            counted_in: vec![0; ram.pages()],
            ram,
        }
    }

    /// A machine in the state firmware hands over to a supervisor: traps
    /// delegated, counters readable, translation off.
    pub fn with_firmware(ram_bytes: usize) -> Machine {
        let mut machine = Machine::bare(ram_bytes);
        machine.firmware = true;
        machine.state = State {
            medeleg: 0xb1ff,
            mideleg: 0x222,
            mcounteren: 7,
            ..State::new(Mode::Supervisor)
        };
        machine
    }

    pub fn ram(&self) -> &Ram {
        &self.ram
    }

    /// Characters sent since the last call.
    pub fn take_sent(&mut self) -> Vec<Sent> {
        std::mem::take(&mut self.sent)
    }

    /// Runs up to step `target`.
    pub fn run(&mut self, target: u64) -> Stop {
        self.run_observed(target, false, &mut Nobody)
    }

    /// Runs up to step `target`, showing each instruction to `observer`, and
    /// returning early after each sleep if `stop_on_sleep` is set.
    pub fn run_observed<O: Observer>(
        &mut self,
        target: u64,
        stop_on_sleep: bool,
        observer: &mut O,
    ) -> Stop {
        loop {
            if let Some(halt) = self.state.halted {
                return Stop::Halted(halt);
            }
            if self.state.steps >= target {
                return Stop::Target;
            }
            if let Some(interrupt) = self.state.interrupt() {
                // Taking an interrupt is a step of its own, so that every
                // instant between two instructions has a number.
                self.state.steps += 1;
                self.state.enter_trap(cause::INTERRUPT | interrupt, 0);
                self.end_epoch();
                continue;
            }
            let epoch_end = (self.state.steps / EPOCH + 1) * EPOCH;
            let limit = target.min(epoch_end).min(self.timer_limit());
            let exit = self.exec(limit, observer);
            self.end_epoch();
            match exit {
                Exit::Limit | Exit::Changed => {}
                Exit::Observer => return Stop::Observer,
                Exit::Wait => {
                    self.sleep();
                    if stop_on_sleep && self.state.halted.is_none() {
                        return Stop::Slept;
                    }
                }
            }
        }
    }

    /// Empties the TLB at the end of an epoch; see `mmu`.
    fn end_epoch(&mut self) {
        if self.state.steps % EPOCH == 0 {
            self.tlb.flush();
        }
    }

    /// Step at which the timer interrupts the hart in its present mode.
    fn timer_limit(&self) -> u64 {
        let state = &self.state;
        let enabled = state.mie & STIP != 0
            && (state.mode == Mode::User
                || state.mode == Mode::Supervisor && state.mstatus & status::SIE != 0);
        if enabled {
            // `interrupt` said the deadline is not reached yet.
            state.deadline_step()
        } else {
            u64::MAX
        }
    }

    /// Waits for an interrupt by moving the clock to the next timer deadline.
    /// Pacing against the visitor's clock is left to the host.
    fn sleep(&mut self) {
        let state = &mut self.state;
        if state.pending() & state.mie != 0 {
            return;
        }
        if state.mie & STIP == 0 || state.deadline == u64::MAX {
            state.halted = Some(Halt::Asleep);
            return;
        }
        state.slept += state.deadline - state.ticks();
    }

    /// Digest of the whole machine: registers, devices and RAM.
    pub fn digest(&self) -> u64 {
        const K: u64 = 0x9e37_79b9_7f4a_7c15;
        let mix = |h: u64, v: u64| {
            let h = (h ^ v).wrapping_mul(K);
            h ^ h >> 32
        };
        // Four lanes let the RAM pass run at memory speed.
        let mut lanes = [1u64, 2, 3, 4];
        for chunk in self.ram.bytes().chunks_exact(32) {
            for (lane, word) in lanes.iter_mut().zip(chunk.chunks_exact(8)) {
                *lane = mix(*lane, u64::from_le_bytes(word.try_into().expect("8 bytes")));
            }
        }
        let mut h = lanes.into_iter().fold(0, mix);
        self.state.for_each_word(|v| h = mix(h, v));
        h
    }

    /// Decodes the instruction at a virtual address, without side effects.
    pub fn peek_insn(&self, va: u64) -> Option<(u32, Insn)> {
        let mut bytes = [0; 4];
        let bits = match self.peek(va, &mut bytes) {
            0 | 1 => return None,
            2 | 3 => u16::from_le_bytes([bytes[0], bytes[1]]) as u32,
            _ => u32::from_le_bytes(bytes),
        };
        let insn = decode(bits);
        let bits = if insn.halfwords() == 1 { bits & 0xffff } else { bits };
        Some((bits, insn))
    }

    /// Replaces the whole state when travelling to a snapshot. `pages` lists
    /// what differs in RAM.
    pub(crate) fn restore<'a>(
        &mut self,
        state: &State,
        pages: impl Iterator<Item = (usize, &'a [u8; PAGE_SIZE])>,
    ) {
        for (index, data) in pages {
            self.ram.restore_page(index, data);
            self.code.invalidate(index);
        }
        self.state = state.clone();
        self.tlb.flush();
        self.sent.clear();
        self.counted_in.fill(0);
    }

    /// Notes that a page is written. The TLB starts each epoch empty, so the
    /// first store to a page in an epoch always comes here.
    pub(crate) fn count_written(&mut self, pa: u64) {
        let epoch = (self.state.steps / EPOCH) as u32 + 1;
        let page = (pa - RAM_BASE) as usize / PAGE_SIZE;
        if self.counted_in[page] != epoch {
            self.counted_in[page] = epoch;
            self.pages_written += 1;
        }
    }

    pub(crate) fn load(&mut self, pa: u64, data: &[u8]) {
        let offset = self.ram.offset(pa, data.len()).expect("image fits in RAM");
        self.ram.load(offset, data);
    }

    pub fn ram_end(&self) -> u64 {
        RAM_BASE + self.ram.len() as u64
    }
}
