//! Decode cache: one array of [`Insn`] per physical page that holds code.
//!
//! Each halfword of the page has a slot, filled when the instruction starting
//! there first runs. Stores to a decoded page clear the slots they overlap, so
//! the cache always agrees with memory and `fence.i` has nothing to do. An
//! instruction cache that could go stale would be hidden state, and hidden
//! state would make a replay diverge.

use crate::isa::{decode, is_wide, Insn};
use crate::ram::{Ram, PAGE_SIZE};

pub(crate) const HALFWORDS: usize = PAGE_SIZE / 2;

/// One slot per halfword and two markers, reached when execution falls off the
/// end: the second follows a wide instruction in the last halfword.
pub(crate) type Slots = [Insn; HALFWORDS + 2];

const NONE: u32 = u32::MAX;
/// 16 KiB each; Linux and a shell need about 300.
const MAX_PAGES: usize = 2048;
/// A page of code that takes this many stores has been reused for data.
const STORES_BEFORE_DROP: u8 = 64;

pub(crate) struct CodeCache {
    pages: Vec<Box<Slots>>,
    free: Vec<u32>,
    /// RAM page to index in `pages`.
    index: Vec<u32>,
    stores: Vec<u8>,
}

/// What a store did to the decoded code of its page.
#[derive(PartialEq, Eq)]
pub(crate) enum Stored {
    /// The page holds no decoded code.
    Data,
    /// It still does: later stores must be reported too.
    Code,
    /// It no longer does. Fetch entries leading to it must be withdrawn.
    Dropped,
}

pub(crate) fn blank_slots() -> Box<Slots> {
    let mut slots = Box::new([Insn::UNDECODED; HALFWORDS + 2]);
    slots[HALFWORDS] = Insn::PAGE_END;
    slots[HALFWORDS + 1] = Insn::PAGE_END;
    slots
}

impl CodeCache {
    pub fn new(ram_pages: usize) -> CodeCache {
        CodeCache {
            pages: Vec::new(),
            free: Vec::new(),
            index: vec![NONE; ram_pages],
            stores: vec![0; ram_pages],
        }
    }

    pub fn is_full(&self) -> bool {
        self.free.is_empty() && self.pages.len() >= MAX_PAGES
    }

    pub fn holds(&self, page: usize) -> bool {
        self.index[page] != NONE
    }

    /// Forgets everything. Host addresses given by `slots` are dead afterwards.
    pub fn clear(&mut self) {
        self.pages.clear();
        self.free.clear();
        self.index.fill(NONE);
    }

    /// Host address of the slots of a RAM page. The allocation lasts until
    /// `clear`, even if the page is dropped meanwhile.
    pub fn slots(&mut self, page: usize) -> usize {
        if self.index[page] == NONE {
            let slot = self.free.pop().unwrap_or_else(|| {
                self.pages.push(blank_slots());
                self.pages.len() as u32 - 1
            });
            self.index[page] = slot;
            self.stores[page] = 0;
        }
        self.pages[self.index[page] as usize].as_ptr() as usize
    }

    /// Clears the slots that a store overlaps.
    pub fn note_store(&mut self, page: usize, offset: usize, size: usize) -> Stored {
        let index = self.index[page];
        if index == NONE {
            return Stored::Data;
        }
        self.stores[page] += 1;
        if self.stores[page] >= STORES_BEFORE_DROP {
            self.pages[index as usize][..HALFWORDS].fill(Insn::UNDECODED);
            self.free.push(index);
            self.index[page] = NONE;
            return Stored::Dropped;
        }
        // An instruction that starts one halfword earlier may reach the store.
        let first = (offset / 2).saturating_sub(1);
        let last = (offset + size - 1) / 2;
        self.pages[index as usize][first..=last].fill(Insn::UNDECODED);
        Stored::Code
    }

    /// Forgets one page after its content was replaced by a restore.
    pub fn invalidate(&mut self, page: usize) {
        let index = self.index[page];
        if index != NONE {
            self.pages[index as usize][..HALFWORDS].fill(Insn::UNDECODED);
        }
    }

    /// Decodes the instruction at `offset` of a RAM page that has slots.
    pub fn fill(&mut self, ram: &Ram, page: usize, offset: usize) {
        let at = page * PAGE_SIZE + offset;
        let low = ram.read(at, 2) as u16;
        let insn = if !is_wide(low) {
            decode(low as u32)
        } else if offset + 4 > PAGE_SIZE {
            Insn::STRADDLE
        } else {
            decode(ram.read(at, 4) as u32)
        };
        self.pages[self.index[page] as usize][offset / 2] = insn;
    }
}
