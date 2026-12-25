//! Packs what a debugger needs to know about the guest programs.
//!
//! usage: rembobine-symbols <output> <name>=<elf file>...
//!
//! The kernel's debugging information takes about a hundred megabytes. The
//! page needs three things from it: which function and variable an address
//! belongs to, which source line, and which calls were inlined there. The
//! format is described by its reader, `crates/core/src/symbols.rs`.

use gimli::{AttributeValue, DebuggingInformationEntry, Dwarf, EndianSlice, LittleEndian, Unit};
use object::{Object, ObjectSection, ObjectSymbol, SymbolKind};
use std::collections::HashMap;

type Slice<'a> = EndianSlice<'a, LittleEndian>;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let output = args.next().ok_or("missing output path")?;
    let mut packed = rembobine::symbols::MAGIC.to_vec();
    let programs: Vec<String> = args.collect();
    uint(&mut packed, programs.len() as u64);
    for arg in &programs {
        let (name, path) = arg.split_once('=').ok_or("expected name=path")?;
        let file = std::fs::read(path)?;
        let program = Program::read(&file)?;
        let before = packed.len();
        program.write(name, &mut packed);
        eprintln!(
            "{name}: {} symbols, {} lines, {} inlined ranges, {} bytes",
            program.symbols.len(),
            program.lines.len(),
            program.inlines.len(),
            packed.len() - before
        );
    }
    rembobine::symbols::Symbols::parse(&packed).ok_or("the packed file does not read back")?;
    std::fs::write(output, packed)?;
    Ok(())
}

/// Strings numbered in order of appearance.
#[derive(Default)]
struct Texts {
    index: HashMap<String, u32>,
    list: Vec<String>,
}

impl Texts {
    fn number(&mut self, text: &str) -> u32 {
        if let Some(&number) = self.index.get(text) {
            return number;
        }
        let number = self.list.len() as u32;
        self.index.insert(text.into(), number);
        self.list.push(text.into());
        number
    }
}

#[derive(Default)]
struct Program {
    files: Texts,
    inline_names: Texts,
    /// Start, size, whether it is a variable, name.
    symbols: Vec<(u64, u64, bool, String)>,
    /// Start, file, line; line 0 ends a stretch of known code.
    lines: Vec<(u64, u32, u32)>,
    inlines: Vec<Inline>,
    offsets: Vec<(String, u64)>,
}

/// Structure members the debugger reads in guest memory.
const MEMBERS: [(&str, &str); 2] = [("task_struct", "pid"), ("task_struct", "comm")];

struct Inline {
    start: u64,
    end: u64,
    depth: u32,
    name: u32,
    file: u32,
    line: u32,
}

impl Program {
    fn read(file: &[u8]) -> Result<Program> {
        let elf = object::File::parse(file)?;
        let mut program = Program::default();
        program.read_symbols(&elf);

        let section = |id: gimli::SectionId| -> Result<Slice> {
            let data = match elf.section_by_name(id.name()) {
                Some(section) => section.data()?,
                None => &[],
            };
            Ok(EndianSlice::new(data, LittleEndian))
        };
        let dwarf = Dwarf::load(section)?;
        let mut units = dwarf.units();
        while let Some(header) = units.next()? {
            let unit = dwarf.unit(header)?;
            let files = program.read_lines(&dwarf, &unit)?;
            program.read_inlines(&dwarf, &unit, &files)?;
        }
        program.tidy();
        Ok(program)
    }

    fn read_symbols(&mut self, elf: &object::File) {
        // Only what the machine loads: debugging sections have symbols too.
        let sections: HashMap<_, _> = elf
            .sections()
            .filter(|s| s.address() != 0)
            .map(|s| (s.index(), s.address() + s.size()))
            .collect();
        let mut found: Vec<(u64, u64, bool, String)> = Vec::new();
        for symbol in elf.symbols() {
            let (Ok(name), Some(section)) = (symbol.name(), symbol.section_index()) else {
                continue;
            };
            // Local labels and the markers of the mapping symbols.
            if name.is_empty() || name.starts_with(['.', '$']) || name.starts_with("__UNIQUE_ID") {
                continue;
            }
            let variable = match symbol.kind() {
                SymbolKind::Data => true,
                SymbolKind::Text | SymbolKind::Label | SymbolKind::Unknown => false,
                _ => continue,
            };
            let Some(&end) = sections.get(&section) else { continue };
            if symbol.address() >= end {
                continue;
            }
            // GCC marks the functions it specialised; the source does not.
            let name = [".isra.", ".constprop."]
                .iter()
                .fold(name, |name, mark| name.split(mark).next().unwrap_or(name));
            found.push((symbol.address(), symbol.size(), variable, name.into()));
        }
        // Where several symbols share an address, keep one that has a size,
        // which the marks of the linker script lack, and the shortest name.
        found.sort_by(|a, b| {
            (a.0, a.1 == 0, a.2, a.3.len(), &a.3).cmp(&(b.0, b.1 == 0, b.2, b.3.len(), &b.3))
        });
        found.dedup_by_key(|s| s.0);
        // Labels have no size: they reach to the next symbol.
        let starts: Vec<u64> = found.iter().map(|s| s.0).collect();
        self.symbols = found
            .into_iter()
            .enumerate()
            .map(|(i, (start, size, variable, name))| {
                let next = starts.get(i + 1).map_or(start + 4096, |&n| n);
                (start, if size > 0 { size } else { next - start }, variable, name)
            })
            .collect();
    }

    /// Reads the line table of a unit. Returns the numbers of its files.
    fn read_lines(&mut self, dwarf: &Dwarf<Slice>, unit: &Unit<Slice>) -> Result<Vec<u32>> {
        let Some(program) = unit.line_program.clone() else { return Ok(Vec::new()) };
        let comp_dir = unit.comp_dir.map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let header = program.header().clone();
        // DWARF 5 numbers files from 0, earlier versions from 1.
        let last = header.file_names().len() as u64;
        let mut files = Vec::new();
        for index in 0..=last {
            let path = match header.file(index) {
                Some(file) => {
                    let text = |value| -> Result<String> {
                        Ok(dwarf.attr_string(unit, value)?.to_string_lossy().into_owned())
                    };
                    let name = text(file.path_name())?;
                    let dir = match file.directory(&header) {
                        Some(dir) => text(dir)?,
                        None => String::new(),
                    };
                    source_path(&comp_dir, &dir, &name)
                }
                None => String::new(),
            };
            files.push(self.files.number(&path));
        }

        let mut rows = program.rows();
        let mut sequence: Vec<(u64, u32, u32)> = Vec::new();
        while let Some((_, row)) = rows.next_row()? {
            let address = row.address();
            if row.end_sequence() {
                sequence.push((address, 0, 0));
                // Discarded sections keep their line programs, at address 0.
                if sequence[0].0 >= 4096 {
                    self.lines.append(&mut sequence);
                }
                sequence.clear();
                continue;
            }
            let file = files.get(row.file_index() as usize).copied().unwrap_or(0);
            let line = row.line().map_or(0, |line| line.get() as u32);
            sequence.push((address, file, line));
        }
        Ok(files)
    }

    fn read_inlines(
        &mut self,
        dwarf: &Dwarf<Slice>,
        unit: &Unit<Slice>,
        files: &[u32],
    ) -> Result<()> {
        let mut entries = unit.entries();
        // Nesting of the inlined calls above the present entry.
        let mut inside: Vec<isize> = Vec::new();
        // The structure being described, if it is one of interest.
        let mut structure: Option<(&str, isize)> = None;
        while let Some(entry) = entries.next_dfs()? {
            let level = entry.depth();
            inside.retain(|&outer| outer < level);
            structure = structure.filter(|&(_, outer)| outer < level);
            let name_is = |wanted: &str| {
                entry
                    .attr_value(gimli::DW_AT_name)
                    .and_then(|name| dwarf.attr_string(unit, name).ok())
                    .is_some_and(|name| name.slice() == wanted.as_bytes())
            };
            match entry.tag() {
                gimli::DW_TAG_structure_type => {
                    let found = MEMBERS.iter().find(|(name, _)| name_is(name));
                    structure = found.map(|&(name, _)| (name, level));
                }
                gimli::DW_TAG_member => {
                    if let Some((name, outer)) = structure {
                        let member = MEMBERS.iter().find(|m| m.0 == name && name_is(m.1));
                        let offset = entry
                            .attr_value(gimli::DW_AT_data_member_location)
                            .and_then(|value| value.udata_value());
                        if let (Some((_, member)), Some(offset), true) =
                            (member, offset, level == outer + 1)
                        {
                            self.offsets.push((format!("{name}.{member}"), offset));
                        }
                    }
                }
                _ => {}
            }
            if entry.tag() != gimli::DW_TAG_inlined_subroutine {
                continue;
            }
            let depth = inside.len() as u32;
            inside.push(level);
            let Some(name) = name_of(dwarf, unit, entry, 0)? else { continue };
            let name = self.inline_names.number(&name);
            let number = |at| entry.attr_value(at).and_then(|value| value.udata_value());
            let file = match entry.attr_value(gimli::DW_AT_call_file) {
                Some(AttributeValue::FileIndex(index)) => files.get(index as usize).copied(),
                _ => None,
            };
            let file = file.unwrap_or(0);
            let line = number(gimli::DW_AT_call_line).unwrap_or(0) as u32;
            let mut ranges = dwarf.die_ranges(unit, entry)?;
            while let Some(range) = ranges.next()? {
                if range.begin >= 4096 && range.end > range.begin {
                    let (start, end) = (range.begin, range.end);
                    self.inlines.push(Inline { start, end, depth, name, file, line });
                }
            }
        }
        Ok(())
    }

    fn tidy(&mut self) {
        // An end marker must not hide a stretch that starts where it stands.
        self.lines.sort_by_key(|&(start, _, line)| (start, line != 0));
        let mut kept: Vec<(u64, u32, u32)> = Vec::with_capacity(self.lines.len());
        for &line in &self.lines {
            if kept.last().is_some_and(|last| last.0 == line.0) {
                kept.pop();
            }
            if kept.last().is_none_or(|last| (last.1, last.2) != (line.1, line.2)) {
                kept.push(line);
            }
        }
        self.lines = kept;
        self.inlines.sort_by_key(|i| (i.start, i.depth));
        self.offsets.sort();
        self.offsets.dedup();
    }

    fn write(&self, name: &str, out: &mut Vec<u8>) {
        text(out, name);
        texts(out, &self.files.list);

        uint(out, self.symbols.len() as u64);
        let mut at = 0;
        for (start, size, variable, name) in &self.symbols {
            uint(out, start.wrapping_sub(at));
            uint(out, size << 1 | *variable as u64);
            text(out, name);
            at = *start;
        }

        uint(out, self.lines.len() as u64);
        let (mut at, mut file, mut line) = (0u64, 0u32, 0i64);
        for &(start, next_file, next_line) in &self.lines {
            // The end of a stretch keeps the file and line of what precedes.
            let changed = next_file != file && next_line != 0;
            uint(out, (start.wrapping_sub(at) / 2) << 1 | changed as u64);
            if changed {
                uint(out, next_file as u64);
                file = next_file;
            }
            int(out, next_line as i64 - line);
            (at, line) = (start, next_line as i64);
        }

        texts(out, &self.inline_names.list);
        uint(out, self.inlines.len() as u64);
        let mut at = 0;
        for i in &self.inlines {
            uint(out, i.start.wrapping_sub(at) / 2);
            uint(out, (i.end - i.start) / 2);
            for v in [i.depth, i.name, i.file, i.line] {
                uint(out, v as u64);
            }
            at = i.start;
        }

        uint(out, self.offsets.len() as u64);
        for (member, offset) in &self.offsets {
            text(out, member);
            uint(out, *offset);
        }
    }
}

/// Follows an inlined call to the function it came from.
fn name_of(
    dwarf: &Dwarf<Slice>,
    unit: &Unit<Slice>,
    entry: &DebuggingInformationEntry<Slice>,
    hops: u32,
) -> Result<Option<String>> {
    if let Some(name) = entry.attr_value(gimli::DW_AT_name) {
        return Ok(Some(dwarf.attr_string(unit, name)?.to_string_lossy().into_owned()));
    }
    if hops == 4 {
        return Ok(None);
    }
    for link in [gimli::DW_AT_abstract_origin, gimli::DW_AT_specification] {
        if let Some(AttributeValue::UnitRef(offset)) = entry.attr_value(link) {
            return name_of(dwarf, unit, &unit.entry(offset)?, hops + 1);
        }
    }
    Ok(None)
}

/// Path of a source file from the root of its project.
fn source_path(comp_dir: &str, dir: &str, name: &str) -> String {
    let full = if name.starts_with('/') {
        name.to_string()
    } else if dir.starts_with('/') {
        format!("{dir}/{name}")
    } else {
        format!("{comp_dir}/{dir}/{name}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in full.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            _ => parts.push(part),
        }
    }
    // Everything up to `linux-6.18.70`, `busybox-1.37.0` and so on.
    let versioned = |part: &&str| {
        ["linux-", "busybox-", "musl-"].iter().any(|p| part.starts_with(p))
            && part.ends_with(|c: char| c.is_ascii_digit())
    };
    match parts.iter().rposition(versioned) {
        Some(root) => {
            let project = parts[root].split('-').next().unwrap_or_default();
            let path = parts[root + 1..].join("/");
            if project == "linux" {
                path
            } else {
                format!("{project}/{path}")
            }
        }
        None => match parts[..] {
            // The example programs, compiled from guest/programs.
            ["usr", "src", name] => format!("guest/programs/{name}"),
            _ => format!("/{}", parts.join("/")),
        },
    }
}

fn uint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn int(out: &mut Vec<u8>, v: i64) {
    uint(out, (v << 1 ^ v >> 63) as u64);
}

fn text(out: &mut Vec<u8>, text: &str) {
    uint(out, text.len() as u64);
    out.extend(text.as_bytes());
}

fn texts(out: &mut Vec<u8>, list: &[String]) {
    uint(out, list.len() as u64);
    for item in list {
        text(out, item);
    }
}
