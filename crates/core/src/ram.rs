//! Guest memory, with the bookkeeping that snapshots and the decode cache need.

use std::alloc::{alloc_zeroed, dealloc, handle_alloc_error, Layout};
use std::ptr::NonNull;

pub const PAGE_SHIFT: u32 = 12;
pub const PAGE_SIZE: usize = 1 << PAGE_SHIFT;
pub const PAGE_MASK: u64 = !(PAGE_SIZE as u64 - 1);

/// Physical address of the first byte of RAM.
pub const RAM_BASE: u64 = 0x8000_0000;

/// A page-aligned block of guest RAM that never moves.
///
/// Interpreter fast paths keep raw pointers into it (see `mmu`), which is why
/// it is not a `Vec`: the allocation lives exactly as long as this value.
pub struct Ram {
    base: NonNull<u8>,
    pages: usize,
    dirty: Vec<bool>,
    dirty_list: Vec<u32>,
}

// The pointer is owned, like a `Box<[u8]>` would be.
unsafe impl Send for Ram {}

impl Ram {
    pub fn new(bytes: usize) -> Ram {
        assert!(
            bytes > 0 && bytes % PAGE_SIZE == 0,
            "RAM size must be a multiple of the page size"
        );
        let layout = Self::layout(bytes);
        // SAFETY: the layout has a non-zero size.
        let base = unsafe { alloc_zeroed(layout) };
        let base = NonNull::new(base).unwrap_or_else(|| handle_alloc_error(layout));
        let pages = bytes / PAGE_SIZE;
        Ram { base, pages, dirty: vec![false; pages], dirty_list: Vec::new() }
    }

    fn layout(bytes: usize) -> Layout {
        Layout::from_size_align(bytes, PAGE_SIZE).expect("valid RAM layout")
    }

    pub fn pages(&self) -> usize {
        self.pages
    }

    pub fn len(&self) -> usize {
        self.pages * PAGE_SIZE
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the allocation spans `len` initialised bytes.
        unsafe { std::slice::from_raw_parts(self.base.as_ptr(), self.len()) }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and `&mut self` makes the borrow exclusive.
        unsafe { std::slice::from_raw_parts_mut(self.base.as_ptr(), self.len()) }
    }

    /// Offset of `size` bytes at physical address `pa`, if they are all in RAM.
    #[inline]
    pub fn offset(&self, pa: u64, size: usize) -> Option<usize> {
        let offset = pa.wrapping_sub(RAM_BASE);
        let end = offset.checked_add(size as u64)?;
        (end <= self.len() as u64).then_some(offset as usize)
    }

    pub fn page(&self, index: usize) -> &[u8; PAGE_SIZE] {
        self.bytes()[index * PAGE_SIZE..][..PAGE_SIZE].try_into().expect("one page")
    }

    /// Address of a page in the host's memory, for the fast paths.
    #[inline]
    pub(crate) fn host_page(&self, index: usize) -> usize {
        debug_assert!(index < self.pages);
        self.base.as_ptr() as usize + index * PAGE_SIZE
    }

    /// Little-endian read of 1, 2, 4 or 8 bytes at an offset checked by
    /// [`Ram::offset`].
    #[inline]
    pub fn read(&self, offset: usize, size: usize) -> u64 {
        let mut word = [0; 8];
        word[..size].copy_from_slice(&self.bytes()[offset..offset + size]);
        u64::from_le_bytes(word)
    }

    /// Little-endian write; the caller stays within one page.
    #[inline]
    pub(crate) fn write(&mut self, offset: usize, size: usize, value: u64) {
        self.mark_dirty(offset / PAGE_SIZE);
        self.bytes_mut()[offset..offset + size].copy_from_slice(&value.to_le_bytes()[..size]);
    }

    /// Copies an image into RAM, before the machine starts.
    pub(crate) fn load(&mut self, offset: usize, data: &[u8]) {
        self.bytes_mut()[offset..offset + data.len()].copy_from_slice(data);
        for page in offset / PAGE_SIZE..(offset + data.len()).div_ceil(PAGE_SIZE) {
            self.mark_dirty(page);
        }
    }

    /// Replaces a page when travelling; the page is clean afterwards.
    pub(crate) fn restore_page(&mut self, index: usize, data: &[u8; PAGE_SIZE]) {
        self.bytes_mut()[index * PAGE_SIZE..][..PAGE_SIZE].copy_from_slice(data);
    }

    #[inline]
    pub(crate) fn mark_dirty(&mut self, page: usize) {
        if !self.dirty[page] {
            self.dirty[page] = true;
            self.dirty_list.push(page as u32);
        }
    }

    /// Pages written since the last call, which starts a new collection.
    ///
    /// The caller must also drop the store fast paths of the TLB: they skip
    /// `mark_dirty` for pages that are already dirty.
    pub(crate) fn take_dirty(&mut self) -> Vec<u32> {
        for &page in &self.dirty_list {
            self.dirty[page as usize] = false;
        }
        std::mem::take(&mut self.dirty_list)
    }
}

impl Drop for Ram {
    fn drop(&mut self) {
        // SAFETY: allocated in `new` with this same layout.
        unsafe { dealloc(self.base.as_ptr(), Self::layout(self.len())) }
    }
}
