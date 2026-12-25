//! Writer for the flattened device tree that describes the machine to Linux.

const MAGIC: u32 = 0xd00d_feed;
const HEADER: usize = 40;
const RESERVATIONS: usize = 16;

pub(crate) struct Fdt {
    structure: Vec<u8>,
    strings: Vec<u8>,
}

impl Fdt {
    pub fn new() -> Fdt {
        Fdt { structure: Vec::new(), strings: Vec::new() }
    }

    fn word(&mut self, v: u32) {
        self.structure.extend(v.to_be_bytes());
    }

    fn padded(&mut self, data: &[u8]) {
        self.structure.extend(data);
        self.structure.resize(self.structure.len().next_multiple_of(4), 0);
    }

    pub fn begin(&mut self, name: &str) {
        self.word(1);
        self.padded(&[name.as_bytes(), &[0]].concat());
    }

    pub fn end(&mut self) {
        self.word(2);
    }

    pub fn bytes(&mut self, name: &str, value: &[u8]) {
        self.word(3);
        self.word(value.len() as u32);
        let at = self.strings.len() as u32;
        self.strings.extend(name.as_bytes());
        self.strings.push(0);
        self.word(at);
        self.padded(value);
    }

    pub fn u32(&mut self, name: &str, values: &[u32]) {
        self.bytes(name, &values.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<_>>());
    }

    pub fn u64(&mut self, name: &str, values: &[u64]) {
        self.bytes(name, &values.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<_>>());
    }

    pub fn text(&mut self, name: &str, values: &[&str]) {
        let joined = values.iter().flat_map(|v| v.bytes().chain([0])).collect::<Vec<_>>();
        self.bytes(name, &joined);
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.word(9);
        let structure_at = HEADER + RESERVATIONS;
        let strings_at = structure_at + self.structure.len();
        let total = strings_at + self.strings.len();
        let header = [
            MAGIC,
            total as u32,
            structure_at as u32,
            strings_at as u32,
            HEADER as u32,
            17, // version
            16, // last compatible version
            0,  // boot hart
            self.strings.len() as u32,
            self.structure.len() as u32,
        ];
        let mut out: Vec<u8> = header.iter().flat_map(|v| v.to_be_bytes()).collect();
        out.resize(structure_at, 0); // empty reservation list
        out.extend(self.structure);
        out.extend(self.strings);
        out
    }
}
