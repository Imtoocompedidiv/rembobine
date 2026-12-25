//! A 64-bit RISC-V machine that is a pure function of its images and of what
//! is typed on its console, and that can therefore be taken back to any
//! instant of its life.
//!
//! - [`Machine`] is the computer: one RV64IMAC hart with Sv39, RAM, firmware.
//! - [`Tape`] records it, takes it back, and searches its past.
//! - [`isa`] and [`disasm`] decode and print its instructions.

mod boot;
mod code;
pub mod disasm;
pub mod effect;
mod exec;
mod fdt;
pub mod hart;
mod initramfs;
pub mod isa;
mod machine;
mod mmu;
mod pages;
mod ram;
mod sbi;
pub mod symbols;
mod tape;
pub mod unwind;

pub use boot::{Linux, LoadError, COMMAND_LINE, RAM_BYTES};
pub use exec::{Nobody, Observer};
pub use hart::{Halt, Mode, State};
pub use machine::{Machine, Sent, Stop};
pub use mmu::{Mapping, EPOCH};
pub use ram::{Ram, PAGE_SIZE, RAM_BASE};
pub use tape::{Activity, Breakpoints, Progress, Query, Search, Take, Tape, Typed};
