//! A JSON writer, enough for the descriptions the page reads.

use std::fmt::Write;

#[derive(Default)]
pub struct Json {
    out: String,
    /// Whether the next value follows another in the same container.
    follows: bool,
}

impl Json {
    pub fn finish(self) -> Vec<u8> {
        self.out.into_bytes()
    }

    fn separate(&mut self) {
        if std::mem::replace(&mut self.follows, true) {
            self.out.push(',');
        }
    }

    pub fn object(&mut self, fill: impl FnOnce(&mut Json)) {
        self.nested('{', '}', fill);
    }

    pub fn array(&mut self, fill: impl FnOnce(&mut Json)) {
        self.nested('[', ']', fill);
    }

    fn nested(&mut self, open: char, close: char, fill: impl FnOnce(&mut Json)) {
        self.separate();
        self.out.push(open);
        self.follows = false;
        fill(self);
        self.out.push(close);
        self.follows = true;
    }

    pub fn key(&mut self, name: &str) -> &mut Json {
        self.text(name);
        self.out.push(':');
        self.follows = false;
        self
    }

    pub fn number(&mut self, value: f64) {
        self.separate();
        let _ = write!(self.out, "{value}");
    }

    pub fn boolean(&mut self, value: bool) {
        self.separate();
        self.out.push_str(if value { "true" } else { "false" });
    }

    pub fn hex(&mut self, value: u64) {
        self.separate();
        let _ = write!(self.out, "\"{value:x}\"");
    }

    pub fn text(&mut self, value: &str) {
        self.separate();
        self.out.push('"');
        for c in value.chars() {
            match c {
                '"' | '\\' => self.out.extend(['\\', c]),
                c if (c as u32) < 0x20 => {
                    let _ = write!(self.out, "\\u{:04x}", c as u32);
                }
                c => self.out.push(c),
            }
        }
        self.out.push('"');
    }
}
