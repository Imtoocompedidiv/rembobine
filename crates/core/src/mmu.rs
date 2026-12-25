//! Address translation: Sv39 page walks and a software TLB.
//!
//! The TLB is visible to the guest: until `sfence.vma`, a stale entry may be
//! used, and whether Linux takes a spurious page fault depends on it. For the
//! machine to be a function of its inputs alone, the content of the TLB at
//! step N must not depend on how step N was reached. Two rules ensure it:
//!
//! - the TLB is emptied at every multiple of [`EPOCH`] steps, and snapshots
//!   are only taken there, so that a machine restored with an empty TLB is in
//!   the same state as one that ran through;
//! - an entry has two tags. `arch` says that the translation is cached, and
//!   only guest accesses and flushes change it. `fast` says that the
//!   interpreter may also skip its own bookkeeping (dirty pages, decoded
//!   code, watched addresses). Host-side events clear `fast` alone.

use crate::code::Stored;
use crate::hart::{cause, status, Mode, State, Trap, PPN_MASK};
use crate::isa::{decode, Insn};
use crate::machine::Machine;
use crate::ram::{PAGE_MASK, PAGE_SIZE, RAM_BASE};

/// Steps between two TLB flushes, and granularity of snapshots.
pub const EPOCH: u64 = 1 << 18;

const SETS: usize = 256;
/// User, supervisor, supervisor with SUM, and untranslated.
const CONTEXTS: usize = 4;
const GENERATIONS: u64 = 512;
/// Never equal to a tag that a lookup can compute: bit 0 is always clear there.
const NEVER: u64 = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub(crate) enum Access {
    Read = 0,
    Write = 1,
    Fetch = 2,
}

impl Access {
    fn page_fault(self, va: u64) -> Trap {
        let cause = match self {
            Access::Read => cause::LOAD_PAGE,
            Access::Write => cause::STORE_PAGE,
            Access::Fetch => cause::FETCH_PAGE,
        };
        Trap { cause, value: va }
    }

    fn access_fault(self, va: u64) -> Trap {
        let cause = match self {
            Access::Read => cause::LOAD_ACCESS,
            Access::Write => cause::STORE_ACCESS,
            Access::Fetch => cause::FETCH_ACCESS,
        };
        Trap { cause, value: va }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Entry {
    /// Page address and generation when the fast path is allowed.
    pub fast: u64,
    /// For data, host address of the page minus its virtual address. For
    /// fetches, host address of the decoded page.
    pub host: usize,
    /// Page address and generation of the cached translation.
    arch: u64,
    pa: u64,
}

const EMPTY: Entry = Entry { fast: NEVER, host: 0, arch: NEVER, pa: 0 };

pub(crate) struct Tlb {
    entries: Box<[Entry; SETS * CONTEXTS * 3]>,
    /// Stored in bits 3 to 11 of the tags, so that a flush is an increment.
    pub generation: u64,
}

impl Tlb {
    pub fn new() -> Tlb {
        Tlb { entries: Box::new([EMPTY; SETS * CONTEXTS * 3]), generation: 0 }
    }

    pub fn flush(&mut self) {
        self.generation += 8;
        if self.generation == GENERATIONS * 8 {
            self.entries.fill(EMPTY);
            self.generation = 0;
        }
    }

    /// Withdraws the store fast paths that lead to one physical page.
    fn slow_stores_to(&mut self, pa: u64) {
        let start = Self::base(Access::Write, 0);
        for entry in &mut self.entries[start..start + SETS * CONTEXTS] {
            if entry.pa == pa {
                entry.fast = NEVER;
            }
        }
    }

    /// Withdraws the fetch fast paths, when decoded code is discarded.
    pub fn slow_fetches(&mut self) {
        let start = Self::base(Access::Fetch, 0);
        for entry in &mut self.entries[start..start + SETS * CONTEXTS] {
            entry.fast = NEVER;
        }
    }

    /// Index of the first entry for an access type and context.
    #[inline(always)]
    pub fn base(access: Access, context: usize) -> usize {
        (access as usize * CONTEXTS + context) * SETS
    }

    #[inline(always)]
    pub fn entry(&self, base: usize, va: u64) -> &Entry {
        let index = base + (va >> 12) as usize % SETS;
        debug_assert!(index < self.entries.len());
        // SAFETY: `base` comes from `Tlb::base` with a context below CONTEXTS,
        // so the sum stays below SETS * CONTEXTS * 3.
        unsafe { self.entries.get_unchecked(index) }
    }

    fn entry_mut(&mut self, base: usize, va: u64) -> &mut Entry {
        &mut self.entries[base + (va >> 12) as usize % SETS]
    }
}

pub(crate) const UNTRANSLATED: usize = 3;

fn context(state: &State, mode: Mode) -> usize {
    if mode == Mode::Machine || state.satp >> 60 == 0 {
        UNTRANSLATED
    } else if mode == Mode::User {
        0
    } else {
        1
    }
}

/// TLB context of instruction fetches.
pub(crate) fn fetch_context(state: &State) -> usize {
    context(state, state.mode)
}

/// TLB context of loads and stores.
pub(crate) fn data_context(state: &State) -> usize {
    match context(state, state.data_mode()) {
        1 if state.mstatus & status::SUM != 0 => 2,
        other => other,
    }
}

const V: u64 = 1;
const R: u64 = 1 << 1;
const W: u64 = 1 << 2;
const X: u64 = 1 << 3;
const U: u64 = 1 << 4;
const A: u64 = 1 << 6;
const D: u64 = 1 << 7;
const RESERVED: u64 = 0x7ff << 53;

/// A leaf page table entry and the physical address it gives.
pub struct Mapping {
    pub pa: u64,
    pub flags: u64,
}

impl Machine {
    /// Walks the Sv39 tables without side effects or permission checks.
    pub fn walk(&self, va: u64) -> Option<Mapping> {
        if (va as i64) << 25 >> 25 != va as i64 {
            return None;
        }
        let mut table = (self.state.satp & PPN_MASK) << 12;
        for level in (0..3).rev() {
            let index = va >> (12 + 9 * level) & 511;
            let pte = self.ram.read(self.ram.offset(table + index * 8, 8)?, 8);
            if pte & V == 0 || pte & (R | W) == W || pte & RESERVED != 0 {
                return None;
            }
            let ppn = pte >> 10 & PPN_MASK;
            if pte & (R | X) != 0 {
                let low = (1u64 << (9 * level)) - 1;
                if ppn & low != 0 {
                    return None; // misaligned superpage
                }
                let pa = (ppn | va >> 12 & low) << 12 | va & 0xfff;
                return Some(Mapping { pa, flags: pte & 0xff });
            }
            if pte & (U | A | D) != 0 {
                return None;
            }
            table = ppn << 12;
        }
        None
    }

    /// Translates for the guest, through the TLB. Accessed and dirty bits are
    /// left to software: a page fault is raised where they would be set.
    pub(crate) fn translate(
        &mut self,
        context: usize,
        va: u64,
        access: Access,
    ) -> Result<u64, Trap> {
        let base = Tlb::base(access, context);
        let tag = va & PAGE_MASK | self.tlb.generation;
        let entry = self.tlb.entry(base, va);
        if entry.arch == tag {
            return Ok(entry.pa | va & 0xfff);
        }
        let pa = if context == UNTRANSLATED {
            va
        } else {
            let fault = access.page_fault(va);
            let Mapping { pa, flags } = self.walk(va).ok_or(fault)?;
            let user_ok = match (context, access) {
                (0, _) => flags & U != 0,
                (2, Access::Read | Access::Write) => true,
                _ => flags & U == 0,
            };
            let mxr = self.state.mstatus & status::MXR != 0;
            let allowed = match access {
                Access::Read => flags & R != 0 || mxr && flags & X != 0,
                Access::Write => flags & W != 0 && flags & D != 0,
                Access::Fetch => flags & X != 0,
            };
            if !user_ok || !allowed || flags & A == 0 {
                return Err(fault);
            }
            pa
        };
        if self.ram.offset(pa & PAGE_MASK, PAGE_SIZE).is_none() {
            return Err(access.access_fault(va));
        }
        *self.tlb.entry_mut(base, va) =
            Entry { fast: NEVER, host: 0, arch: tag, pa: pa & PAGE_MASK };
        Ok(pa)
    }

    /// Allows the interpreter to reach the page of `va` directly.
    fn open_fast_path(&mut self, context: usize, va: u64, access: Access) {
        let tag = va & PAGE_MASK | self.tlb.generation;
        let base = Tlb::base(access, context);
        let page = (self.tlb.entry(base, va).pa - RAM_BASE) as usize / PAGE_SIZE;
        let host = self.ram.host_page(page).wrapping_sub((va & PAGE_MASK) as usize);
        let entry = self.tlb.entry_mut(base, va);
        entry.host = host;
        entry.fast = tag;
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn load_slow(&mut self, context: usize, va: u64, size: usize) -> Result<u64, Trap> {
        if (va & 0xfff) as usize + size <= PAGE_SIZE {
            let pa = self.translate(context, va, Access::Read)?;
            self.open_fast_path(context, va, Access::Read);
            return Ok(self.ram.read((pa - RAM_BASE) as usize, size));
        }
        let split = PAGE_SIZE - (va & 0xfff) as usize;
        let next = va.wrapping_add(split as u64);
        let low = self.translate(context, va, Access::Read)?;
        let high = self.translate(context, next, Access::Read)?;
        let low = self.ram.read((low - RAM_BASE) as usize, split);
        let high = self.ram.read((high - RAM_BASE) as usize, size - split);
        Ok(low | high << (8 * split))
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn store_slow(
        &mut self,
        context: usize,
        va: u64,
        size: usize,
        value: u64,
    ) -> Result<(), Trap> {
        if (va & 0xfff) as usize + size <= PAGE_SIZE {
            let pa = self.translate(context, va, Access::Write)?;
            self.count_written(pa);
            if self.store_physical(pa, size, value) {
                self.open_fast_path(context, va, Access::Write);
            }
            return Ok(());
        }
        let split = PAGE_SIZE - (va & 0xfff) as usize;
        let next = va.wrapping_add(split as u64);
        // Both halves are translated before either is written.
        let low = self.translate(context, va, Access::Write)?;
        let high = self.translate(context, next, Access::Write)?;
        self.store_physical(low, split, value);
        self.store_physical(high, size - split, value >> (8 * split));
        Ok(())
    }

    /// Writes within one page and does the bookkeeping. Returns whether later
    /// stores to the page may skip it.
    fn store_physical(&mut self, pa: u64, size: usize, value: u64) -> bool {
        let offset = (pa - RAM_BASE) as usize;
        self.ram.write(offset, size, value);
        let page = offset / PAGE_SIZE;
        let stored = self.code.note_store(page, offset % PAGE_SIZE, size);
        if stored == Stored::Dropped {
            self.tlb.slow_fetches();
        }
        let mut watched = false;
        if let Some(watch) = &mut self.watch {
            watched = (watch.pa - RAM_BASE) as usize / PAGE_SIZE == page;
            if pa < watch.pa + watch.len && watch.pa < pa + size as u64 {
                watch.last = Some(self.state.steps);
            }
        }
        stored != Stored::Code && !watched
    }

    /// Finds the decoded page for an instruction address, and makes sure that
    /// the instruction itself is decoded.
    #[cold]
    #[inline(never)]
    pub(crate) fn fetch_slow(&mut self, context: usize, pc: u64) -> Result<usize, Trap> {
        let pa = self.translate(context, pc, Access::Fetch)?;
        let page = (pa - RAM_BASE) as usize / PAGE_SIZE;
        if !self.code.holds(page) {
            if self.code.is_full() {
                self.code.clear();
                self.tlb.slow_fetches();
            }
            // Stores to this page must now invalidate what is decoded.
            self.tlb.slow_stores_to(pa & PAGE_MASK);
        }
        let host = self.code.slots(page);
        self.code.fill(&self.ram, page, (pa & 0xfff) as usize);
        let tag = pc & PAGE_MASK | self.tlb.generation;
        let entry = self.tlb.entry_mut(Tlb::base(Access::Fetch, context), pc);
        entry.host = host;
        entry.fast = tag;
        Ok(host)
    }

    /// Decodes a wide instruction whose second half is on the next page.
    #[cold]
    #[inline(never)]
    pub(crate) fn fetch_straddling(&mut self, context: usize, pc: u64) -> Result<Insn, Trap> {
        let low = self.translate(context, pc, Access::Fetch)?;
        let high = self.translate(context, pc.wrapping_add(2), Access::Fetch)?;
        let low = self.ram.read((low - RAM_BASE) as usize, 2);
        let high = self.ram.read((high - RAM_BASE) as usize, 2);
        Ok(decode((low | high << 16) as u32))
    }

    /// Reads guest memory the way a debugger does: current address space, no
    /// permission checks, no effect on the machine.
    pub fn peek(&self, va: u64, buf: &mut [u8]) -> usize {
        let mut done = 0;
        while done < buf.len() {
            let at = va.wrapping_add(done as u64);
            let Some(pa) = self.peek_address(at) else { break };
            let n = (PAGE_SIZE - (at & 0xfff) as usize).min(buf.len() - done);
            let Some(offset) = self.ram.offset(pa, n) else { break };
            buf[done..done + n].copy_from_slice(&self.ram.bytes()[offset..offset + n]);
            done += n;
        }
        done
    }

    pub fn peek_u64(&self, va: u64) -> Option<u64> {
        let mut word = [0; 8];
        (self.peek(va, &mut word) == 8).then(|| u64::from_le_bytes(word))
    }

    /// Physical address behind `va` at this instant.
    pub fn peek_address(&self, va: u64) -> Option<u64> {
        if self.state.mode == Mode::Machine || self.state.satp >> 60 == 0 {
            Some(va)
        } else {
            self.walk(va).map(|m| m.pa)
        }
    }
}
