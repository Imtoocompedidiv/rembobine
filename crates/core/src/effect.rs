//! What the next instruction is about to do, beyond moving registers around.

use crate::hart::Mode;
use crate::isa::Op;
use crate::machine::Machine;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Nothing outside the registers.
    Internal,
    /// An interrupt is taken instead of the instruction.
    Interrupt(u64),
    /// The page of the instruction is not mapped, and the fetch traps.
    Fault,
    Load {
        address: u64,
        size: u32,
    },
    Store {
        address: u64,
        size: u32,
        value: u64,
    },
    /// Firmware call that sends a character to the console.
    Print(u8),
    /// Firmware call that asks for a typed character.
    ReadConsole,
    /// Firmware call that sets the timer, in ticks.
    SetTimer(u64),
    /// Another firmware call, by extension number.
    Firmware(u64),
    /// Linux system call.
    SystemCall {
        number: u64,
    },
    /// The hart is about to sleep.
    Sleep,
}

pub fn next_effect(machine: &Machine) -> Effect {
    let state = &machine.state;
    if let Some(interrupt) = state.interrupt() {
        return Effect::Interrupt(interrupt);
    }
    let Some(insn) = machine.peek_insn(state.pc) else { return Effect::Fault };
    let x = &state.x;
    let base = x[insn.rs1()];
    let address = base.wrapping_add(insn.imm as i64 as u64);
    let value = x[insn.rs2()];
    match insn.op {
        Op::Lb | Op::Lbu => Effect::Load { address, size: 1 },
        Op::Lh | Op::Lhu => Effect::Load { address, size: 2 },
        Op::Lw | Op::Lwu => Effect::Load { address, size: 4 },
        Op::Ld => Effect::Load { address, size: 8 },
        Op::LrW => Effect::Load { address: base, size: 4 },
        Op::LrD => Effect::Load { address: base, size: 8 },
        Op::Sb => Effect::Store { address, size: 1, value: value & 0xff },
        Op::Sh => Effect::Store { address, size: 2, value: value & 0xffff },
        Op::Sw => Effect::Store { address, size: 4, value: value & 0xffff_ffff },
        Op::Sd => Effect::Store { address, size: 8, value },
        Op::Wfi => Effect::Sleep,
        Op::Ecall if state.mode == Mode::User => Effect::SystemCall { number: x[17] },
        Op::Ecall if state.mode == Mode::Supervisor => match (x[17], x[16]) {
            (1, _) => Effect::Print(x[10] as u8),
            (2, _) => Effect::ReadConsole,
            (0, _) | (0x5449_4d45, 0) => Effect::SetTimer(x[10]),
            (extension, _) => Effect::Firmware(extension),
        },
        _ => Effect::Internal,
    }
}

/// Name of the trap in `scause`, for a frame that was interrupted.
pub fn trap_name(cause: u64) -> &'static str {
    match cause {
        0x8000_0000_0000_0005 => "timer interrupt",
        0x8000_0000_0000_0001 => "software interrupt",
        0 => "misaligned fetch",
        1 => "fetch access fault",
        2 => "illegal instruction",
        3 => "breakpoint",
        5 => "load access fault",
        7 => "store access fault",
        8 => "system call",
        12 => "instruction page fault",
        13 => "load page fault",
        15 => "store page fault",
        _ => "trap",
    }
}

/// Name of a RISC-V Linux system call, for those a small userland makes.
#[rustfmt::skip]
pub fn system_call_name(number: u64) -> Option<&'static str> {
    Some(match number {
        17 => "getcwd", 23 => "dup", 24 => "dup3", 25 => "fcntl", 29 => "ioctl",
        33 => "mknodat", 34 => "mkdirat", 35 => "unlinkat", 36 => "symlinkat", 37 => "linkat",
        39 => "umount2", 40 => "mount", 43 => "statfs", 48 => "faccessat", 49 => "chdir",
        52 => "fchmod", 53 => "fchmodat", 54 => "fchownat", 56 => "openat", 57 => "close",
        59 => "pipe2", 61 => "getdents64", 62 => "lseek", 63 => "read", 64 => "write",
        65 => "readv", 66 => "writev", 71 => "sendfile", 72 => "pselect6", 73 => "ppoll",
        78 => "readlinkat", 79 => "newfstatat", 80 => "fstat", 88 => "utimensat",
        93 => "exit", 94 => "exit_group", 96 => "set_tid_address", 98 => "futex",
        99 => "set_robust_list", 101 => "nanosleep", 113 => "clock_gettime",
        115 => "clock_nanosleep", 116 => "syslog", 124 => "sched_yield", 129 => "kill",
        130 => "tkill", 131 => "tgkill", 134 => "rt_sigaction", 135 => "rt_sigprocmask",
        137 => "rt_sigtimedwait", 139 => "rt_sigreturn", 142 => "reboot", 153 => "times",
        154 => "setpgid", 155 => "getpgid", 156 => "getsid", 157 => "setsid", 160 => "uname",
        161 => "sethostname", 163 => "getrlimit", 165 => "getrusage", 166 => "umask",
        167 => "prctl", 169 => "gettimeofday", 172 => "getpid", 173 => "getppid",
        174 => "getuid", 175 => "geteuid", 176 => "getgid", 177 => "getegid", 178 => "gettid",
        179 => "sysinfo", 214 => "brk", 215 => "munmap", 216 => "mremap", 220 => "clone",
        221 => "execve", 222 => "mmap", 226 => "mprotect", 233 => "madvise", 260 => "wait4",
        261 => "prlimit64", 276 => "renameat2", 278 => "getrandom", 291 => "statx",
        439 => "faccessat2",
        _ => return None,
    })
}
