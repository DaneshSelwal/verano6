//! XER and P6 XML support for Verano 6.
//!
//! XER is a tab-separated text format: an `ERMHDR` header line, then tables.
//! Each table is `%T <name>`, one `%F <field>…` line and `%R <value>…` rows;
//! the file ends with `%E`. V6 keeps every table it reads, so saving a file
//! that came from P6 changes only the fields V6 calculates or edits.

mod calendar;
mod model;
mod p6xml;
mod xml;

pub use p6xml::{from_p6_xml, is_p6_xml, read_schedule_file};

pub use model::{
    load_project, load_schedule, new_xer, next_id, project_list, update_xer, update_xer_structure,
};

use std::fmt;

#[derive(Debug)]
pub enum XerError {
    NotXer,
    MissingTable(&'static str),
    NoProject,
    Io(std::io::Error),
    /// A P6 XML file that could not be read.
    BadXml(String),
}

impl fmt::Display for XerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            XerError::NotXer => write!(f, "this is not an XER file (no ERMHDR header)"),
            XerError::MissingTable(t) => write!(f, "the XER file has no {t} table"),
            XerError::NoProject => write!(f, "the XER file contains no project"),
            XerError::Io(e) => write!(f, "{e}"),
            XerError::BadXml(m) => write!(f, "the P6 XML file could not be read: {m}"),
        }
    }
}

impl std::error::Error for XerError {}

impl From<std::io::Error> for XerError {
    fn from(e: std::io::Error) -> Self {
        XerError::Io(e)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    /// Single-byte Western encoding, as written by most Windows P6 exports.
    Latin1,
}

#[derive(Debug, Clone)]
pub struct Table {
    pub name: String,
    pub fields: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    pub fn new(name: &str, fields: &[&str]) -> Self {
        Self {
            name: name.into(),
            fields: fields.iter().map(|f| f.to_string()).collect(),
            rows: Vec::new(),
        }
    }

    pub fn col(&self, field: &str) -> Option<usize> {
        self.fields.iter().position(|f| f == field)
    }

    pub fn get<'a>(&self, row: &'a [String], field: &str) -> Option<&'a str> {
        self.col(field)
            .and_then(|i| row.get(i))
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }

    /// Set a field on a row, adding the column to the table if needed.
    pub fn set(&mut self, row: usize, field: &str, value: String) {
        let i = match self.col(field) {
            Some(i) => i,
            None => {
                self.fields.push(field.into());
                self.fields.len() - 1
            }
        };
        let r = &mut self.rows[row];
        if r.len() <= i {
            r.resize(i + 1, String::new());
        }
        r[i] = value;
    }
}

#[derive(Debug, Clone)]
pub struct XerFile {
    pub header: String,
    pub tables: Vec<Table>,
    pub encoding: Encoding,
    pub crlf: bool,
}

impl XerFile {
    pub fn parse(bytes: &[u8]) -> Result<Self, XerError> {
        let (text, encoding) = match std::str::from_utf8(bytes) {
            Ok(s) => (s.to_owned(), Encoding::Utf8),
            Err(_) => (bytes.iter().map(|&b| b as char).collect(), Encoding::Latin1),
        };
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let crlf = text.contains("\r\n");
        let mut lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
        let header = lines.next().unwrap_or_default();
        if !header.starts_with("ERMHDR") {
            return Err(XerError::NotXer);
        }
        let mut tables: Vec<Table> = Vec::new();
        for line in lines {
            let mut parts = line.split('\t');
            match parts.next() {
                Some("%T") => tables.push(Table {
                    name: parts.next().unwrap_or("").into(),
                    fields: vec![],
                    rows: vec![],
                }),
                Some("%F") => {
                    if let Some(t) = tables.last_mut() {
                        t.fields = parts.map(String::from).collect();
                    }
                }
                Some("%R") => {
                    if let Some(t) = tables.last_mut() {
                        t.rows.push(parts.map(String::from).collect());
                    }
                }
                Some("%E") => break,
                _ => {}
            }
        }
        Ok(Self {
            header: header.into(),
            tables,
            encoding,
            crlf,
        })
    }

    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|t| t.name == name)
    }

    pub fn table_mut(&mut self, name: &str) -> Option<&mut Table> {
        self.tables.iter_mut().find(|t| t.name == name)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let nl = if self.crlf { "\r\n" } else { "\n" };
        let mut s = String::new();
        s.push_str(&self.header);
        s.push_str(nl);
        for t in &self.tables {
            s.push_str("%T\t");
            s.push_str(&t.name);
            s.push_str(nl);
            s.push_str("%F\t");
            s.push_str(&t.fields.join("\t"));
            s.push_str(nl);
            for r in &t.rows {
                s.push_str("%R\t");
                s.push_str(&r.join("\t"));
                s.push_str(nl);
            }
        }
        s.push_str("%E");
        s.push_str(nl);
        match self.encoding {
            Encoding::Utf8 => s.into_bytes(),
            Encoding::Latin1 => s
                .chars()
                .map(|c| if (c as u32) < 256 { c as u8 } else { b'?' })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests;
