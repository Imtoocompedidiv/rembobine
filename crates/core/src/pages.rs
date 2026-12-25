//! Persistent images of RAM, sharing every page that did not change.
//!
//! An image is a two-level table of page numbers in the store. Capturing one
//! copies the pages written since the previous image and the table blocks that
//! lead to them; everything else is shared and reference counted, across
//! branches of history as well.
//!
//! A page number is never reused while an image refers to it. Two live images
//! with the same number at the same place therefore prove that the page was
//! not written between them, which lets searches skip whole intervals.

use crate::ram::{Ram, PAGE_SIZE};

const BLOCK: usize = 64;
const ARENA_PAGES: usize = 64;

/// One image of RAM. Freed explicitly, with [`PageStore::release`].
#[derive(Debug)]
pub(crate) struct Image {
    blocks: Box<[u32]>,
}

struct Block {
    pages: [u32; BLOCK],
    owners: u32,
}

#[derive(Default)]
pub(crate) struct PageStore {
    arenas: Vec<Box<[[u8; PAGE_SIZE]]>>,
    page_owners: Vec<u32>,
    free_pages: Vec<u32>,
    blocks: Vec<Block>,
    free_blocks: Vec<u32>,
}

impl PageStore {
    /// Bytes held by the pages and tables in use.
    pub fn bytes(&self) -> usize {
        (self.page_owners.len() - self.free_pages.len()) * PAGE_SIZE
            + (self.blocks.len() - self.free_blocks.len()) * std::mem::size_of::<Block>()
    }

    fn page(&self, number: u32) -> &[u8; PAGE_SIZE] {
        &self.arenas[number as usize / ARENA_PAGES][number as usize % ARENA_PAGES]
    }

    fn add_page(&mut self, data: &[u8; PAGE_SIZE]) -> u32 {
        let number = self.free_pages.pop().unwrap_or_else(|| {
            let number = self.page_owners.len();
            if number % ARENA_PAGES == 0 {
                self.arenas.push(vec![[0; PAGE_SIZE]; ARENA_PAGES].into_boxed_slice());
            }
            self.page_owners.push(0);
            number as u32
        });
        self.page_owners[number as usize] = 1;
        self.arenas[number as usize / ARENA_PAGES][number as usize % ARENA_PAGES] = *data;
        number
    }

    fn add_block(&mut self, pages: [u32; BLOCK]) -> u32 {
        let block = Block { pages, owners: 1 };
        if let Some(number) = self.free_blocks.pop() {
            self.blocks[number as usize] = block;
            number
        } else {
            self.blocks.push(block);
            self.blocks.len() as u32 - 1
        }
    }

    /// Copies all of RAM.
    pub fn capture_all(&mut self, ram: &Ram) -> Image {
        // Untouched memory is a single page of zeros, shared.
        let zeros = self.add_page(&[0; PAGE_SIZE]);
        let blocks = (0..ram.pages().div_ceil(BLOCK))
            .map(|block| {
                let mut pages = [zeros; BLOCK];
                for (i, page) in pages.iter_mut().enumerate() {
                    let index = block * BLOCK + i;
                    if index < ram.pages() && ram.page(index).iter().any(|&b| b != 0) {
                        *page = self.add_page(ram.page(index));
                    } else {
                        self.page_owners[zeros as usize] += 1;
                    }
                }
                self.add_block(pages)
            })
            .collect();
        self.disown_page(zeros);
        Image { blocks }
    }

    /// An image equal to `before` except for the `written` pages.
    pub fn capture(&mut self, before: &Image, ram: &Ram, written: &[u32]) -> Image {
        let mut image = self.share(before);
        for &index in written {
            let (slot, i) = (index as usize / BLOCK, index as usize % BLOCK);
            let page = self.add_page(ram.page(index as usize));
            let old = image.blocks[slot];
            if self.blocks[old as usize].owners > 1 {
                let pages = self.blocks[old as usize].pages;
                for page in pages {
                    self.page_owners[page as usize] += 1;
                }
                self.blocks[old as usize].owners -= 1;
                image.blocks[slot] = self.add_block(pages);
            }
            let block = image.blocks[slot] as usize;
            let replaced = std::mem::replace(&mut self.blocks[block].pages[i], page);
            self.disown_page(replaced);
        }
        image
    }

    /// Another reference to the same image.
    pub fn share(&mut self, image: &Image) -> Image {
        for &block in &image.blocks {
            self.blocks[block as usize].owners += 1;
        }
        Image { blocks: image.blocks.clone() }
    }

    pub fn release(&mut self, image: Image) {
        for &number in &image.blocks {
            let block = &mut self.blocks[number as usize];
            block.owners -= 1;
            if block.owners == 0 {
                for page in block.pages {
                    self.disown_page(page);
                }
                self.free_blocks.push(number);
            }
        }
    }

    fn disown_page(&mut self, number: u32) {
        let owners = &mut self.page_owners[number as usize];
        *owners -= 1;
        if *owners == 0 {
            self.free_pages.push(number);
        }
    }

    pub fn page_of(&self, image: &Image, index: usize) -> &[u8; PAGE_SIZE] {
        self.page(self.number(image, index))
    }

    fn number(&self, image: &Image, index: usize) -> u32 {
        self.blocks[image.blocks[index / BLOCK] as usize].pages[index % BLOCK]
    }

    /// True if the page was written between the two images.
    pub fn differs(&self, a: &Image, b: &Image, index: usize) -> bool {
        self.number(a, index) != self.number(b, index)
    }

    /// Indexes of the pages that differ between two images.
    pub fn changes<'a>(&'a self, a: &'a Image, b: &'a Image) -> impl Iterator<Item = usize> + 'a {
        a.blocks
            .iter()
            .zip(&b.blocks)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .flat_map(move |(slot, (&a, &b))| {
                let (a, b) = (&self.blocks[a as usize].pages, &self.blocks[b as usize].pages);
                (0..BLOCK).filter(move |&i| a[i] != b[i]).map(move |i| slot * BLOCK + i)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_share_and_free_their_pages() {
        let mut ram = Ram::new(1 << 20);
        let mut store = PageStore::default();
        ram.load(5 * PAGE_SIZE, &[7; 10]);
        ram.take_dirty();
        let first = store.capture_all(&ram);
        let baseline = store.bytes();

        ram.load(5 * PAGE_SIZE, &[8; 10]);
        ram.load(200 * PAGE_SIZE, &[9; 10]);
        let written = ram.take_dirty();
        let second = store.capture(&first, &ram, &written);
        assert_eq!(store.changes(&first, &second).collect::<Vec<_>>(), [5, 200]);
        assert!(store.differs(&first, &second, 5) && !store.differs(&first, &second, 6));
        assert_eq!(store.page_of(&first, 5)[0], 7);
        assert_eq!(store.page_of(&second, 5)[0], 8);

        // A third image owns only what it changed.
        ram.load(5 * PAGE_SIZE, &[10; 10]);
        let written = ram.take_dirty();
        let third = store.capture(&second, &ram, &written);
        store.release(second);
        assert_eq!(store.page_of(&third, 200)[0], 9);
        store.release(third);
        assert_eq!(store.bytes(), baseline);
        store.release(first);
        assert_eq!(store.bytes(), 0);
    }
}
