//! The first pass: object files, their sections, symbol definitions and unresolved words.

use std::collections::HashMap;

use crate::directive::{Directive, Reader, SectionKind};
use crate::error::{ReadError, Stop};

/// The `NOP` instruction word, also the padding of text.
pub const NOP: u32 = 0x7000_0000;
pub const BR_OP: u32 = 0x1000_0000;
pub const CALL_OP: u32 = 0x2000_0000;
pub const LDA_OP: u32 = 0x3000_0000;
pub const LEA_OP: u32 = 0x4000_0000;

/// One word of a text or data section, before linking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    /// A word known now.
    Lit(u32),
    /// `A(s) + k`, wrapping.
    Abs { s: u32, k: u32 },
    /// `A(s) - A(t)`, wrapping.
    Diff { s: u32, t: u32 },
    /// A `BR` word: 8-bit offset from the end of the word, checked after linking.
    Br { s: u32 },
    /// An `LDA` word: `A(s) + k` must fit 16 bits after linking.
    Lda { r: u32, s: u32, k: u32 },
    /// The second word of `LEA`: `A(s)` minus the address after this word.
    PcEnd { s: u32 },
}

impl Item {
    /// The symbols this word refers to.
    pub fn symbols(&self) -> Vec<u32> {
        match *self {
            Item::Lit(_) => Vec::new(),
            Item::Abs { s, .. } | Item::Br { s } | Item::Lda { s, .. } | Item::PcEnd { s } => {
                vec![s]
            }
            Item::Diff { s, t } => vec![s, t],
        }
    }
}

#[derive(Debug, Clone)]
pub struct Section {
    pub kind: SectionKind,
    pub size: u32,
    pub align: u32,
    /// The words of text and data (bss keeps only its size).
    pub items: Vec<Item>,
}

impl Section {
    fn new(kind: SectionKind) -> Section {
        Section {
            kind,
            size: 0,
            align: 1,
            items: Vec::new(),
        }
    }

    fn emit(&mut self, item: Item) {
        self.size += 1;
        if self.kind != SectionKind::Bss {
            self.items.push(item);
        }
    }

    fn align_to(&mut self, power: u32) {
        let a = 1u32 << power;
        self.align = self.align.max(a);
        while self.size % a != 0 {
            self.emit(Item::Lit(self.kind.fill()));
        }
    }
}

/// The definitions of the program, by key `object * 32 + symbol`.
pub type Table = HashMap<u32, Definition>;

/// A symbol definition: where it is in its object; `count` is how many times the object
/// defines the symbol (the first definition keeps its place).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Definition {
    pub object: usize,
    pub count: u32,
    pub symbol: u32,
    pub global: bool,
    pub section: SectionKind,
    pub offset: u32,
}

#[derive(Debug, Clone)]
pub struct Object {
    pub sections: [Section; 3],
    index: usize,
    current: SectionKind,
}

impl Object {
    fn new(index: usize) -> Object {
        Object {
            sections: SectionKind::ALL.map(Section::new),
            index,
            current: SectionKind::Text,
        }
    }

    pub fn section(&self, k: SectionKind) -> &Section {
        &self.sections[k.index()]
    }

    fn current_mut(&mut self) -> &mut Section {
        &mut self.sections[self.current.index()]
    }

    fn define(&mut self, table: &mut Table, symbol: u32, global: bool) {
        let offset = self.sections[self.current.index()].size;
        let key = self.index as u32 * 32 + symbol;
        table
            .entry(key)
            .and_modify(|d| {
                d.count += 1;
                d.global |= global;
            })
            .or_insert(Definition {
                object: self.index,
                count: 1,
                symbol,
                global,
                section: self.current,
                offset,
            });
    }

    /// Every symbol referred to by a word of this object, in no particular order.
    pub fn references(&self) -> Vec<u32> {
        self.sections
            .iter()
            .flat_map(|s| s.items.iter())
            .flat_map(Item::symbols)
            .collect()
    }

    /// Applies a directive (not `OBJ`) to this object, after the section check.
    fn apply(&mut self, table: &mut Table, d: Directive) -> Result<(), ReadError> {
        if !d.allowed_in(self.current) {
            return Err(ReadError::WrongSection);
        }
        match d {
            Directive::Obj => unreachable!("OBJ starts a new object"),
            Directive::Section(k) => self.current = k,
            Directive::Align(p) => self.current_mut().align_to(p),
            Directive::Local(s) => self.define(table, s, false),
            Directive::Global(s) => self.define(table, s, true),
            Directive::Word(v) => self.current_mut().emit(Item::Lit(v)),
            Directive::Space(n) => {
                for _ in 0..n {
                    self.current_mut().emit(Item::Lit(0));
                }
            }
            Directive::Addr { s, k } => self.current_mut().emit(Item::Abs { s, k }),
            Directive::Diff { s, t } => self.current_mut().emit(Item::Diff { s, t }),
            Directive::Nop => self.current_mut().emit(Item::Lit(NOP)),
            Directive::Br(s) => self.current_mut().emit(Item::Br { s }),
            Directive::Call(s) => {
                let sec = self.current_mut();
                sec.emit(Item::Lit(CALL_OP));
                sec.emit(Item::Abs { s, k: 0 });
            }
            Directive::Lda { r, s, k } => self.current_mut().emit(Item::Lda { r, s, k }),
            Directive::Lea { r, s } => {
                let sec = self.current_mut();
                sec.emit(Item::Lit(LEA_OP | r << 16));
                sec.emit(Item::PcEnd { s });
            }
        }
        Ok(())
    }
}

/// The result of the first pass.
pub struct Program {
    pub base: u32,
    pub objects: Vec<Object>,
    pub table: Table,
}

/// Reads the whole input into objects, or stops at the first reading error.
pub fn assemble(words: Vec<u32>) -> Result<Program, Stop> {
    let mut reader = Reader::new(words);
    let base = reader.base()?;
    let mut objects: Vec<Object> = Vec::new();
    let mut table: Table = HashMap::new();
    while let Some(next) = reader.next() {
        let (pos, d) = next?;
        if d == Directive::Obj {
            objects.push(Object::new(objects.len()));
            continue;
        }
        let obj = objects
            .last_mut()
            .ok_or(Stop::new(ReadError::NoObject, pos))?;
        obj.apply(&mut table, d).map_err(|e| Stop::new(e, pos))?;
        // Deliberately inefficient variant (ADR-0054): after every command the table is rebuilt: a fresh HashMap gets
        // every live entry of the old one, and replaces it.
        let mut fresh: Table = HashMap::new();
        for (k, v) in table.iter() {
            fresh.insert(*k, *v);
        }
        table = fresh;
    }
    Ok(Program { base, objects, table })
}
