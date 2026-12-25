//! The interpreter loop.
//!
//! Instructions are taken from the decode cache of the current page. `idx` is
//! the halfword index of the program counter in that page, so that straight
//! code and near branches never touch the address translation; the loop goes
//! back to `'page` when the program counter leaves the page.
//!
//! A single countdown (`n` against `limit`) stands for every asynchronous
//! event: the caller picks as limit the first of the target step, the timer
//! and the end of the epoch.

use crate::code::HALFWORDS;
use crate::hart::{cause, Effect, Mode, State, Trap};
use crate::isa::{Insn, Op};
use crate::machine::Machine;
use crate::mmu::{data_context, fetch_context, Access, Tlb};
use crate::ram::PAGE_MASK;

/// Sees every instruction before it executes. The loop is compiled once per
/// implementation, so an inactive observer costs nothing.
pub trait Observer {
    const ACTIVE: bool = true;
    /// Returns true to stop before this instruction.
    fn before(&mut self, step: u64, pc: u64, insn: Insn, state: &State) -> bool;
}

/// The observer of an ordinary run.
pub struct Nobody;

impl Observer for Nobody {
    const ACTIVE: bool = false;
    fn before(&mut self, _: u64, _: u64, _: Insn, _: &State) -> bool {
        false
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Exit {
    /// The step limit was reached.
    Limit,
    /// Something changed that the loop had cached: privilege, address space,
    /// interrupt enables, timer.
    Changed,
    /// The hart waits for an interrupt.
    Wait,
    /// The observer asked to stop.
    Observer,
}

impl Machine {
    /// Runs until step `limit` or until something needs the caller.
    pub(crate) fn exec<O: Observer>(&mut self, limit: u64, observer: &mut O) -> Exit {
        let mut n = self.state.steps;
        let mut pc = self.state.pc;

        let generation = self.tlb.generation;
        let fetch = fetch_context(&self.state);
        let data = data_context(&self.state);
        let fetch_base = Tlb::base(Access::Fetch, fetch);
        let read_base = Tlb::base(Access::Read, data);
        let write_base = Tlb::base(Access::Write, data);

        'page: loop {
            if n == limit {
                self.state.steps = n;
                self.state.pc = pc;
                return Exit::Limit;
            }
            let page_va = pc & PAGE_MASK;
            let mut idx = (pc & 0xfff) as usize / 2;
            let entry = self.tlb.entry(fetch_base, pc);
            let mut slots = if entry.fast == page_va | generation {
                entry.host as *const Insn
            } else {
                match self.fetch_slow(fetch, pc) {
                    Ok(host) => host as *const Insn,
                    Err(trap) => return self.trap(n, pc, trap),
                }
            };

            loop {
                if n == limit {
                    self.state.steps = n;
                    self.state.pc = page_va.wrapping_add(idx as u64 * 2);
                    return Exit::Limit;
                }
                debug_assert!(idx < HALFWORDS + 2);
                // SAFETY: `slots` points to a `Slots` array that lives until
                // `CodeCache::clear`, called only by `fetch_slow`, after which
                // the pointer is replaced. `idx` is below HALFWORDS after a
                // jump; falling through adds at most 2, and the slots at
                // HALFWORDS and HALFWORDS + 1 are PAGE_END, which leave the
                // page.
                let insn = unsafe { *slots.add(idx) };

                macro_rules! pc {
                    () => {
                        page_va.wrapping_add(idx as u64 * 2)
                    };
                }

                if O::ACTIVE
                    && insn.halfwords() != 0
                    && observer.before(n, pc!(), insn, &self.state)
                {
                    self.state.steps = n;
                    self.state.pc = pc!();
                    return Exit::Observer;
                }

                let next = idx + insn.halfwords();
                n += 1;

                macro_rules! x {
                    // SAFETY: `Insn` guarantees register fields below REGS.
                    ($r:expr) => {
                        *unsafe { self.state.x.get_unchecked($r) }
                    };
                }
                macro_rules! set {
                    ($v:expr) => {{
                        let v: u64 = $v;
                        // SAFETY: as above.
                        *unsafe { self.state.x.get_unchecked_mut(insn.rd()) } = v;
                    }};
                }
                macro_rules! rs1 {
                    () => {
                        x!(insn.rs1())
                    };
                }
                macro_rules! rs2 {
                    () => {
                        x!(insn.rs2())
                    };
                }
                macro_rules! imm {
                    () => {
                        insn.imm as i64 as u64
                    };
                }
                macro_rules! trap {
                    ($trap:expr) => {
                        return self.trap(n - 1, pc!(), $trap)
                    };
                }
                macro_rules! illegal {
                    () => {
                        trap!(Trap { cause: cause::ILLEGAL, value: insn.imm as u32 as u64 })
                    };
                }
                /// Saves the position after this instruction, for an exit.
                macro_rules! leave {
                    ($exit:expr) => {{
                        self.state.steps = n;
                        self.state.pc = page_va.wrapping_add(next as u64 * 2);
                        return $exit;
                    }};
                }
                macro_rules! jump_near {
                    () => {{
                        let target = (idx as isize).wrapping_add(insn.imm as isize >> 1) as usize;
                        if target < HALFWORDS {
                            idx = target;
                            continue;
                        }
                        pc = pc!().wrapping_add(imm!());
                        continue 'page;
                    }};
                }
                macro_rules! branch {
                    ($cond:expr) => {
                        if $cond {
                            jump_near!()
                        }
                    };
                }
                macro_rules! load {
                    ($ty:ty, $via:ty) => {{
                        const SIZE: usize = std::mem::size_of::<$ty>();
                        let va = rs1!().wrapping_add(imm!());
                        let entry = self.tlb.entry(read_base, va);
                        let value =
                            if va & (PAGE_MASK | (SIZE as u64 - 1)) | generation == entry.fast {
                                let host = entry.host.wrapping_add(va as usize) as *const $ty;
                                // SAFETY: a fast tag is only set on entries whose
                                // `host` leads to a page of guest RAM. The access
                                // is aligned, hence within that page.
                                <$ty>::from_le(unsafe { host.read() })
                            } else {
                                match self.load_slow(data, va, SIZE) {
                                    Ok(value) => value as $ty,
                                    Err(trap) => trap!(trap),
                                }
                            };
                        set!(value as $via as u64);
                    }};
                }
                macro_rules! store {
                    ($ty:ty) => {{
                        const SIZE: usize = std::mem::size_of::<$ty>();
                        let va = rs1!().wrapping_add(imm!());
                        let value = rs2!();
                        let entry = self.tlb.entry(write_base, va);
                        if va & (PAGE_MASK | (SIZE as u64 - 1)) | generation == entry.fast {
                            let host = entry.host.wrapping_add(va as usize) as *mut $ty;
                            // SAFETY: as for loads.
                            unsafe { host.write((value as $ty).to_le()) }
                        } else {
                            self.state.steps = n - 1;
                            if let Err(trap) = self.store_slow(data, va, SIZE, value) {
                                trap!(trap);
                            }
                        }
                    }};
                }
                macro_rules! amo {
                    ($ty:ty, |$old:ident, $new:ident| $result:expr) => {{
                        const SIZE: usize = std::mem::size_of::<$ty>();
                        let va = rs1!();
                        let $new = rs2!() as $ty;
                        self.state.steps = n - 1;
                        match self.amo_load(data, va, SIZE) {
                            Ok(value) => {
                                let $old = value as $ty;
                                let result: $ty = $result;
                                if let Err(trap) = self.store_slow(data, va, SIZE, result as u64) {
                                    trap!(trap);
                                }
                                set!($old as i64 as u64);
                            }
                            Err(trap) => trap!(trap),
                        }
                    }};
                }

                match insn.op {
                    Op::Undecoded => {
                        n -= 1;
                        match self.fetch_slow(fetch, pc!()) {
                            Ok(host) => slots = host as *const Insn,
                            Err(trap) => return self.trap(n, pc!(), trap),
                        }
                        continue;
                    }
                    Op::PageEnd => {
                        n -= 1;
                        pc = pc!();
                        continue 'page;
                    }
                    Op::Straddle => {
                        n -= 1;
                        match self.fetch_straddling(fetch, pc!()) {
                            // The scratch page has every other slot undecoded,
                            // which leads back to the real page.
                            Ok(insn) => {
                                self.scratch[idx] = insn;
                                slots = self.scratch.as_ptr();
                            }
                            Err(trap) => return self.trap(n, pc!(), trap),
                        }
                        continue;
                    }
                    Op::Illegal => illegal!(),

                    Op::Lui => set!(imm!()),
                    Op::Auipc => set!(pc!().wrapping_add(imm!())),
                    Op::Jal => {
                        set!(page_va.wrapping_add(next as u64 * 2));
                        jump_near!()
                    }
                    Op::Jalr => {
                        let target = rs1!().wrapping_add(imm!()) & !1;
                        set!(page_va.wrapping_add(next as u64 * 2));
                        if target & PAGE_MASK == page_va {
                            idx = (target & 0xfff) as usize / 2;
                            continue;
                        }
                        pc = target;
                        continue 'page;
                    }
                    Op::Beq => branch!(rs1!() == rs2!()),
                    Op::Bne => branch!(rs1!() != rs2!()),
                    Op::Blt => branch!((rs1!() as i64) < rs2!() as i64),
                    Op::Bge => branch!(rs1!() as i64 >= rs2!() as i64),
                    Op::Bltu => branch!(rs1!() < rs2!()),
                    Op::Bgeu => branch!(rs1!() >= rs2!()),

                    Op::Lb => load!(u8, i8),
                    Op::Lh => load!(u16, i16),
                    Op::Lw => load!(u32, i32),
                    Op::Ld => load!(u64, u64),
                    Op::Lbu => load!(u8, u8),
                    Op::Lhu => load!(u16, u16),
                    Op::Lwu => load!(u32, u32),
                    Op::Sb => store!(u8),
                    Op::Sh => store!(u16),
                    Op::Sw => store!(u32),
                    Op::Sd => store!(u64),

                    Op::Addi => set!(rs1!().wrapping_add(imm!())),
                    Op::Slti => set!(((rs1!() as i64) < insn.imm as i64) as u64),
                    Op::Sltiu => set!((rs1!() < imm!()) as u64),
                    Op::Xori => set!(rs1!() ^ imm!()),
                    Op::Ori => set!(rs1!() | imm!()),
                    Op::Andi => set!(rs1!() & imm!()),
                    Op::Slli => set!(rs1!() << (insn.imm & 63)),
                    Op::Srli => set!(rs1!() >> (insn.imm & 63)),
                    Op::Srai => set!((rs1!() as i64 >> (insn.imm & 63)) as u64),

                    Op::Add => set!(rs1!().wrapping_add(rs2!())),
                    Op::Sub => set!(rs1!().wrapping_sub(rs2!())),
                    Op::Sll => set!(rs1!() << (rs2!() & 63)),
                    Op::Slt => set!(((rs1!() as i64) < rs2!() as i64) as u64),
                    Op::Sltu => set!((rs1!() < rs2!()) as u64),
                    Op::Xor => set!(rs1!() ^ rs2!()),
                    Op::Srl => set!(rs1!() >> (rs2!() & 63)),
                    Op::Sra => set!((rs1!() as i64 >> (rs2!() & 63)) as u64),
                    Op::Or => set!(rs1!() | rs2!()),
                    Op::And => set!(rs1!() & rs2!()),

                    Op::Addiw => set!((rs1!() as i32).wrapping_add(insn.imm) as u64),
                    Op::Slliw => set!(((rs1!() as i32) << (insn.imm & 31)) as u64),
                    Op::Srliw => set!((rs1!() as u32 >> (insn.imm & 31)) as i32 as u64),
                    Op::Sraiw => set!((rs1!() as i32 >> (insn.imm & 31)) as u64),
                    Op::Addw => set!((rs1!() as i32).wrapping_add(rs2!() as i32) as u64),
                    Op::Subw => set!((rs1!() as i32).wrapping_sub(rs2!() as i32) as u64),
                    Op::Sllw => set!(((rs1!() as i32) << (rs2!() & 31)) as u64),
                    Op::Srlw => set!((rs1!() as u32 >> (rs2!() & 31)) as i32 as u64),
                    Op::Sraw => set!((rs1!() as i32 >> (rs2!() & 31)) as u64),

                    Op::Mul => set!(rs1!().wrapping_mul(rs2!())),
                    Op::Mulh => {
                        set!(((rs1!() as i64 as i128 * rs2!() as i64 as i128) >> 64) as u64)
                    }
                    Op::Mulhsu => {
                        set!(((rs1!() as i64 as i128 * rs2!() as i128) >> 64) as u64)
                    }
                    Op::Mulhu => set!(((rs1!() as u128 * rs2!() as u128) >> 64) as u64),
                    Op::Div => {
                        let (a, b) = (rs1!() as i64, rs2!() as i64);
                        set!(if b == 0 { u64::MAX } else { a.wrapping_div(b) as u64 })
                    }
                    Op::Divu => set!(rs1!().checked_div(rs2!()).unwrap_or(u64::MAX)),
                    Op::Rem => {
                        let (a, b) = (rs1!() as i64, rs2!() as i64);
                        set!(if b == 0 { a } else { a.wrapping_rem(b) } as u64)
                    }
                    Op::Remu => {
                        let (a, b) = (rs1!(), rs2!());
                        set!(if b == 0 { a } else { a % b })
                    }
                    Op::Mulw => set!((rs1!() as i32).wrapping_mul(rs2!() as i32) as u64),
                    Op::Divw => {
                        let (a, b) = (rs1!() as i32, rs2!() as i32);
                        set!(if b == 0 { u64::MAX } else { a.wrapping_div(b) as u64 })
                    }
                    Op::Divuw => {
                        let (a, b) = (rs1!() as u32, rs2!() as u32);
                        set!(a.checked_div(b).unwrap_or(u32::MAX) as i32 as u64)
                    }
                    Op::Remw => {
                        let (a, b) = (rs1!() as i32, rs2!() as i32);
                        set!(if b == 0 { a } else { a.wrapping_rem(b) } as u64)
                    }
                    Op::Remuw => {
                        let (a, b) = (rs1!() as u32, rs2!() as u32);
                        set!(if b == 0 { a } else { a % b } as i32 as u64)
                    }

                    Op::LrW | Op::LrD => {
                        let size = if insn.op == Op::LrW { 4 } else { 8 };
                        match self.load_reserved(data, rs1!(), size) {
                            Ok(value) => set!(value),
                            Err(trap) => trap!(trap),
                        }
                    }
                    Op::ScW | Op::ScD => {
                        let size = if insn.op == Op::ScW { 4 } else { 8 };
                        self.state.steps = n - 1;
                        match self.store_conditional(data, rs1!(), size, rs2!()) {
                            Ok(failed) => set!(failed as u64),
                            Err(trap) => trap!(trap),
                        }
                    }
                    Op::AmoSwapW => amo!(i32, |old, new| new),
                    Op::AmoAddW => amo!(i32, |old, new| old.wrapping_add(new)),
                    Op::AmoXorW => amo!(i32, |old, new| old ^ new),
                    Op::AmoAndW => amo!(i32, |old, new| old & new),
                    Op::AmoOrW => amo!(i32, |old, new| old | new),
                    Op::AmoMinW => amo!(i32, |old, new| old.min(new)),
                    Op::AmoMaxW => amo!(i32, |old, new| old.max(new)),
                    Op::AmoMinuW => amo!(i32, |old, new| (old as u32).min(new as u32) as i32),
                    Op::AmoMaxuW => amo!(i32, |old, new| (old as u32).max(new as u32) as i32),
                    Op::AmoSwapD => amo!(i64, |old, new| new),
                    Op::AmoAddD => amo!(i64, |old, new| old.wrapping_add(new)),
                    Op::AmoXorD => amo!(i64, |old, new| old ^ new),
                    Op::AmoAndD => amo!(i64, |old, new| old & new),
                    Op::AmoOrD => amo!(i64, |old, new| old | new),
                    Op::AmoMinD => amo!(i64, |old, new| old.min(new)),
                    Op::AmoMaxD => amo!(i64, |old, new| old.max(new)),
                    Op::AmoMinuD => amo!(i64, |old, new| (old as u64).min(new as u64) as i64),
                    Op::AmoMaxuD => amo!(i64, |old, new| (old as u64).max(new as u64) as i64),

                    // One hart, and a decode cache that follows every store.
                    Op::Fence | Op::FenceI => {}

                    Op::Csrrw | Op::Csrrs | Op::Csrrc | Op::Csrrwi | Op::Csrrsi | Op::Csrrci => {
                        self.state.steps = n - 1;
                        match self.csr(insn) {
                            Some(Effect::None) => {}
                            Some(Effect::Context) => leave!(Exit::Changed),
                            Some(Effect::Translation) => {
                                self.tlb.flush();
                                leave!(Exit::Changed)
                            }
                            None => {
                                let value = raw_csr(insn);
                                trap!(Trap { cause: cause::ILLEGAL, value })
                            }
                        }
                    }

                    Op::Ecall if self.firmware && self.state.mode == Mode::Supervisor => {
                        self.state.steps = n - 1;
                        self.sbi_call();
                        leave!(Exit::Changed)
                    }
                    Op::Ecall => {
                        let cause = cause::ECALL_U + self.state.mode as u64;
                        trap!(Trap { cause, value: 0 })
                    }
                    Op::Ebreak => trap!(Trap { cause: cause::BREAKPOINT, value: pc!() }),
                    Op::Sret => {
                        if !self.sret_allowed() {
                            illegal!();
                        }
                        self.state.steps = n;
                        self.state.sret();
                        return Exit::Changed;
                    }
                    Op::Mret => {
                        if self.state.mode != Mode::Machine {
                            illegal!();
                        }
                        self.state.steps = n;
                        self.state.mret();
                        return Exit::Changed;
                    }
                    Op::Wfi => {
                        if !self.wfi_allowed() {
                            illegal!();
                        }
                        leave!(Exit::Wait)
                    }
                    Op::SfenceVma => {
                        if !self.sfence_allowed() {
                            illegal!();
                        }
                        // Superpages are cached as separate 4 KiB entries, so
                        // an address operand would not find them all.
                        self.tlb.flush();
                        leave!(Exit::Changed)
                    }
                }
                idx = next;
            }
        }
    }

    /// Takes a synchronous exception as step `step`.
    #[cold]
    #[inline(never)]
    fn trap(&mut self, step: u64, pc: u64, trap: Trap) -> Exit {
        self.state.pc = pc;
        self.state.steps = step + 1;
        self.state.enter_trap(trap.cause, trap.value);
        Exit::Changed
    }

    fn amo_load(&mut self, context: usize, va: u64, size: usize) -> Result<u64, Trap> {
        if va & (size as u64 - 1) != 0 {
            return Err(Trap { cause: cause::STORE_MISALIGNED, value: va });
        }
        // The page must be writable even though this half only reads.
        let pa = self.translate(context, va, Access::Write)?;
        Ok(self.ram.read((pa - crate::ram::RAM_BASE) as usize, size))
    }

    fn load_reserved(&mut self, context: usize, va: u64, size: usize) -> Result<u64, Trap> {
        if va & (size as u64 - 1) != 0 {
            return Err(Trap { cause: cause::LOAD_MISALIGNED, value: va });
        }
        let pa = self.translate(context, va, Access::Read)?;
        self.state.reservation = pa;
        let value = self.ram.read((pa - crate::ram::RAM_BASE) as usize, size);
        Ok(if size == 4 { value as i32 as u64 } else { value })
    }

    /// Returns whether the store failed.
    fn store_conditional(
        &mut self,
        context: usize,
        va: u64,
        size: usize,
        value: u64,
    ) -> Result<bool, Trap> {
        if va & (size as u64 - 1) != 0 {
            return Err(Trap { cause: cause::STORE_MISALIGNED, value: va });
        }
        let pa = self.translate(context, va, Access::Write)?;
        let held = std::mem::replace(&mut self.state.reservation, u64::MAX);
        if held != pa {
            return Ok(true);
        }
        self.store_slow(context, va, size, value)?;
        Ok(false)
    }

    #[inline(never)]
    fn csr(&mut self, insn: Insn) -> Option<Effect> {
        let number = insn.imm as u32;
        let (source, write) = match insn.op {
            Op::Csrrw => (self.state.x[insn.rs1()], true),
            Op::Csrrwi => (insn.rs1() as u64, true),
            Op::Csrrs | Op::Csrrc => (self.state.x[insn.rs1()], insn.rs1() != 0),
            _ => (insn.rs1() as u64, insn.rs1() != 0),
        };
        let old = self.state.read_csr(number)?;
        let effect = if write {
            let new = match insn.op {
                Op::Csrrw | Op::Csrrwi => source,
                Op::Csrrs | Op::Csrrsi => old | source,
                _ => old & !source,
            };
            self.state.write_csr(number, new)?
        } else {
            Effect::None
        };
        self.state.x[insn.rd()] = old;
        Some(effect)
    }

    fn sret_allowed(&self) -> bool {
        use crate::hart::status::TSR;
        match self.state.mode {
            Mode::Machine => true,
            Mode::Supervisor => self.state.mstatus & TSR == 0,
            Mode::User => false,
        }
    }

    fn sfence_allowed(&self) -> bool {
        use crate::hart::status::TVM;
        match self.state.mode {
            Mode::Machine => true,
            Mode::Supervisor => self.state.mstatus & TVM == 0,
            Mode::User => false,
        }
    }

    fn wfi_allowed(&self) -> bool {
        use crate::hart::status::TW;
        match self.state.mode {
            Mode::Machine => true,
            Mode::Supervisor => self.state.mstatus & TW == 0,
            Mode::User => false,
        }
    }
}

/// Rebuilds the encoding of a CSR instruction, the trap value of an illegal one.
fn raw_csr(insn: Insn) -> u64 {
    let funct3 = match insn.op {
        Op::Csrrw => 1,
        Op::Csrrs => 2,
        Op::Csrrc => 3,
        Op::Csrrwi => 5,
        Op::Csrrsi => 6,
        _ => 7,
    };
    let rd = insn.rd() as u64 & 31;
    (insn.imm as u64) << 20 | (insn.rs1() as u64) << 15 | funct3 << 12 | rd << 7 | 0x73
}
