//! The firmware: just enough of the RISC-V Supervisor Binary Interface for
//! Linux to have a clock, a console and an off switch.
//!
//! It runs outside the machine and takes one step per call. The console uses
//! the original one-character call rather than the newer buffered one, because
//! it gives every character its own instruction to travel back to.

use crate::hart::Halt;
use crate::machine::{Machine, Sent};

const A0: usize = 10;
const A1: usize = 11;
const A6: usize = 16;
const A7: usize = 17;

const NOT_SUPPORTED: i64 = -2;

mod extension {
    pub const SET_TIMER: u64 = 0;
    pub const PUTCHAR: u64 = 1;
    pub const GETCHAR: u64 = 2;
    pub const SHUTDOWN: u64 = 8;
    pub const BASE: u64 = 0x10;
    pub const TIME: u64 = 0x5449_4d45;
    pub const SYSTEM_RESET: u64 = 0x5352_5354;
}

impl Machine {
    pub(crate) fn sbi_call(&mut self) {
        let (a0, a1) = (self.state.x[A0], self.state.x[A1]);
        let function = self.state.x[A6];
        let extension = self.state.x[A7];

        // The original calls return a single value in a0.
        let legacy = match extension {
            extension::SET_TIMER => {
                self.state.deadline = a0;
                Some(0)
            }
            extension::PUTCHAR => {
                self.sent.push(Sent { step: self.state.steps, byte: a0 as u8 });
                Some(0)
            }
            extension::GETCHAR => {
                Some(self.state.input.pop_front().map_or(-1, |byte| byte as i64))
            }
            extension::SHUTDOWN => {
                self.state.halted = Some(Halt::PowerOff);
                Some(0)
            }
            _ => None,
        };
        if let Some(value) = legacy {
            self.state.x[A0] = value as u64;
            return;
        }

        let (error, value) = match (extension, function) {
            (extension::BASE, 0) => (0, 2 << 24), // specification 2.0
            (extension::BASE, 1) => (0, 0x7265_6d62), // implementation: "remb"
            (extension::BASE, 2) => (0, 1),
            (extension::BASE, 3) => {
                let known = [extension::BASE, extension::TIME, extension::SYSTEM_RESET];
                (0, (known.contains(&a0) || a0 <= 2 || a0 == extension::SHUTDOWN) as u64)
            }
            (extension::BASE, 4..=6) => (0, 0), // vendor, architecture, version
            (extension::TIME, 0) => {
                self.state.deadline = a0;
                (0, 0)
            }
            (extension::SYSTEM_RESET, 0) => {
                self.state.halted = Some(if a0 == 0 { Halt::PowerOff } else { Halt::Reboot });
                (0, 0)
            }
            _ => (NOT_SUPPORTED, a1),
        };
        self.state.x[A0] = error as u64;
        self.state.x[A1] = value;
    }
}
