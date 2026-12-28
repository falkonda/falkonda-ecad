//! Writes XML.

use std::fmt::Write;

#[derive(Default)]
pub struct Xml {
    text: String,
    open: Vec<&'static str>,
}

pub type Attributes<'a> = &'a [(&'a str, &'a str)];

/// What a text looks like inside of quotes.
fn escaped(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // XML has no way to write these.
            c if c < ' ' => out.push(' '),
            '\u{fffe}' | '\u{ffff}' => out.push(' '),
            c => out.push(c),
        }
    }
}

impl Xml {
    pub fn file() -> Xml {
        Xml { text: "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n".to_owned(), open: Vec::new() }
    }

    fn head(&mut self, name: &str, attributes: Attributes) {
        let depth = 1 + self.open.len();
        let _ = write!(self.text, "{:>depth$}{name}", "<");
        for (key, value) in attributes {
            let _ = write!(self.text, " {key}=\"");
            escaped(value, &mut self.text);
            self.text.push('"');
        }
    }

    pub fn open(&mut self, name: &'static str, attributes: Attributes) {
        self.head(name, attributes);
        self.text.push_str(">\n");
        self.open.push(name);
    }

    pub fn leaf(&mut self, name: &str, attributes: Attributes) {
        self.head(name, attributes);
        self.text.push_str("/>\n");
    }

    pub fn close(&mut self) {
        if let Some(name) = self.open.pop() {
            let depth = self.open.len();
            let _ = writeln!(self.text, "{:depth$}</{name}>", "");
        }
    }

    /// Puts in what was written before.
    pub fn add(&mut self, other: &Xml) {
        self.text.push_str(&other.text);
    }

    pub fn finish(self) -> String {
        self.text
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nests_and_escapes() {
        let mut x = Xml::default();
        x.open("A", &[("b", "<\"&\u{1}")]);
        x.leaf("C", &[]);
        x.close();
        assert_eq!(x.finish(), "<A b=\"&lt;&quot;&amp; \">\n <C/>\n</A>\n");
    }
}
