//! Names for addresses: functions, variables, source lines, inlined calls.
//!
//! The file is written by `rembobine-symbols` from the ELF files of the guest.
//! All numbers are LEB128; addresses are deltas from the previous record. Each
//! program of the guest is linked at its own address, so one search over all
//! of them is unambiguous.

use crate::initramfs::code_segments;
use crate::isa::{decode, Insn};
use crate::machine::Machine;

pub const MAGIC: &[u8; 6] = b"RSYM1\n";

pub struct Symbol {
    pub start: u64,
    pub size: u64,
    pub name: Box<str>,
}

struct Line {
    start: u64,
    file: u32,
    /// Zero where the compiler gave no line.
    line: u32,
}

/// A range of code that belongs to a function inlined at `file:line`.
struct Inline {
    start: u64,
    end: u64,
    depth: u32,
    name: u32,
    file: u32,
    line: u32,
}

pub struct Program {
    pub name: Box<str>,
    files: Vec<Box<str>>,
    symbols: Vec<Symbol>,
    lines: Vec<Line>,
    inline_names: Vec<Box<str>>,
    inlines: Vec<Inline>,
    /// Offsets of the few structure members the debugger reads.
    offsets: Vec<(Box<str>, u64)>,
}

/// A place in the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place<'a> {
    pub file: &'a str,
    pub line: u32,
}

/// A function active at an address: the one in the symbol table, or one the
/// compiler inlined there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Active<'a> {
    pub function: &'a str,
    pub inlined: bool,
    pub place: Option<Place<'a>>,
}

#[derive(Default)]
pub struct Symbols {
    programs: Vec<Program>,
    /// Code of the programs, in the segments of their files.
    code: Vec<(u64, Box<[u8]>)>,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn uint(&mut self) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = self.0.split_first()?;
            self.0 = rest;
            value |= ((byte & 0x7f) as u64) << shift;
            if byte < 0x80 {
                return Some(value);
            }
        }
        None
    }

    fn int(&mut self) -> Option<i64> {
        let v = self.uint()?;
        Some((v >> 1) as i64 ^ -((v & 1) as i64))
    }

    fn count(&mut self) -> Option<usize> {
        let count = self.uint()? as usize;
        // Every record takes at least one byte.
        (count <= self.0.len()).then_some(count)
    }

    fn text(&mut self) -> Option<Box<str>> {
        let len = self.count()?;
        let (text, rest) = self.0.split_at(len);
        self.0 = rest;
        Some(std::str::from_utf8(text).ok()?.into())
    }

    fn texts(&mut self) -> Option<Vec<Box<str>>> {
        (0..self.count()?).map(|_| self.text()).collect()
    }

    fn program(&mut self) -> Option<Program> {
        let name = self.text()?;
        let files = self.texts()?;

        let mut at = 0u64;
        let symbols = (0..self.count()?)
            .map(|_| {
                at = at.wrapping_add(self.uint()?);
                Some(Symbol { start: at, size: self.uint()?, name: self.text()? })
            })
            .collect::<Option<Vec<_>>>()?;

        let (mut at, mut file, mut line) = (0u64, 0u32, 0i64);
        let lines = (0..self.count()?)
            .map(|_| {
                let step_file = self.uint()?;
                at = at.wrapping_add((step_file >> 1) * 2);
                if step_file & 1 != 0 {
                    file = self.uint()? as u32;
                }
                line += self.int()?;
                Some(Line { start: at, file, line: line as u32 })
            })
            .collect::<Option<Vec<_>>>()?;

        let inline_names = self.texts()?;
        let mut at = 0u64;
        let inlines = (0..self.count()?)
            .map(|_| {
                at = at.wrapping_add(self.uint()? * 2);
                Some(Inline {
                    start: at,
                    end: at + self.uint()? * 2,
                    depth: self.uint()? as u32,
                    name: self.uint()? as u32,
                    file: self.uint()? as u32,
                    line: self.uint()? as u32,
                })
            })
            .collect::<Option<Vec<_>>>()?;

        let offsets = (0..self.count()?)
            .map(|_| Some((self.text()?, self.uint()?)))
            .collect::<Option<Vec<_>>>()?;

        let known = |index: u32, table: &[Box<str>]| (index as usize) < table.len();
        let valid = lines.iter().all(|l| l.line == 0 || known(l.file, &files))
            && inlines.iter().all(|i| known(i.file, &files) && known(i.name, &inline_names));
        valid.then_some(Program { name, files, symbols, lines, inline_names, inlines, offsets })
    }
}

impl Symbols {
    pub fn parse(file: &[u8]) -> Option<Symbols> {
        let mut reader = Reader(file.strip_prefix(MAGIC)?);
        let programs = (0..reader.count()?).map(|_| reader.program()).collect::<Option<_>>()?;
        Some(Symbols { programs, code: Vec::new() })
    }

    /// Learns the code of the programs in the initramfs.
    pub fn read_code(&mut self, initramfs: &[u8]) {
        self.code = code_segments(initramfs);
    }

    /// The instruction at an address, from the file of the program if the
    /// process has not loaded that page.
    pub fn insn(&self, machine: &Machine, pc: u64) -> Option<Insn> {
        machine.peek_insn(pc).or_else(|| {
            let mut segments = self.code.iter();
            let bytes = segments.find_map(|(start, code)| {
                code.get(usize::try_from(pc.checked_sub(*start)?).ok()?..)
            })?;
            let mut word = [0; 4];
            let len = bytes.len().min(4);
            word[..len].copy_from_slice(&bytes[..len]);
            (len >= 2).then(|| decode(u32::from_le_bytes(word)))
        })
    }

    pub fn programs(&self) -> &[Program] {
        &self.programs
    }

    /// The program and symbol that contain an address.
    pub fn find(&self, address: u64) -> Option<(&Program, &Symbol)> {
        self.programs.iter().find_map(|program| Some((program, program.symbol(address)?)))
    }

    /// Address and size of a symbol, by name.
    pub fn named(&self, name: &str) -> Option<&Symbol> {
        self.programs.iter().flat_map(|p| &p.symbols).find(|s| &*s.name == name)
    }

    /// Offset of a structure member, such as `task_struct.pid`.
    pub fn offset(&self, member: &str) -> Option<u64> {
        let mut offsets = self.programs.iter().flat_map(|p| &p.offsets);
        offsets.find(|(name, _)| &**name == member).map(|&(_, offset)| offset)
    }

    /// Symbols whose name contains `part`, those that start with it first.
    pub fn matching<'a>(&'a self, part: &'a str) -> Vec<&'a Symbol> {
        let mut found: Vec<&Symbol> = self
            .programs
            .iter()
            .flat_map(|p| &p.symbols)
            .filter(|s| s.name.contains(part))
            .collect();
        found.sort_by_key(|s| (!s.name.starts_with(part), s.name.len()));
        found
    }
}

impl Program {
    pub fn symbol(&self, address: u64) -> Option<&Symbol> {
        let after = self.symbols.partition_point(|s| s.start <= address);
        // Symbols can nest, as labels do in assembly: take the innermost.
        self.symbols[..after].iter().rev().take(8).find(|s| address - s.start < s.size)
    }

    /// Source line of the instruction at an address.
    pub fn place(&self, address: u64) -> Option<Place<'_>> {
        let after = self.lines.partition_point(|l| l.start <= address);
        let line = self.lines[..after].last().filter(|l| l.line != 0)?;
        Some(Place { file: &self.files[line.file as usize], line: line.line })
    }

    /// The functions active at an address, innermost first: calls that the
    /// compiler inlined, then the function in the symbol table.
    pub fn active(&self, address: u64) -> Vec<Active<'_>> {
        let Some(symbol) = self.symbol(address) else { return Vec::new() };
        let after = self.inlines.partition_point(|i| i.start <= address);
        let mut chain: Vec<&Inline> = self.inlines[..after]
            .iter()
            .rev()
            .take_while(|i| i.start >= symbol.start)
            .filter(|i| address < i.end)
            .collect();
        chain.sort_by_key(|i| i.depth);

        let mut active = Vec::with_capacity(chain.len() + 1);
        // Each function is at the line where it calls the next one inwards.
        let mut place = self.place(address);
        for inline in chain.into_iter().rev() {
            let function = &*self.inline_names[inline.name as usize];
            active.push(Active { function, inlined: true, place });
            place = (inline.line != 0)
                .then(|| Place { file: &self.files[inline.file as usize], line: inline.line });
        }
        active.push(Active { function: &symbol.name, inlined: false, place });
        active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_damaged_files() {
        assert!(Symbols::parse(b"").is_none());
        assert!(Symbols::parse(b"RSYM1\n\x05").is_none());
        assert!(Symbols::parse(b"RSYM1\n\x01\x01a\xff\xff\xff\xff\x7f").is_none());
        assert_eq!(Symbols::parse(b"RSYM1\n\x00").map(|s| s.programs.len()), Some(0));
    }
}
