//! Relocation: computes every word of the image from the placed sections, and finds the
//! fields that overflow.

use crate::directive::SectionKind;
use crate::error::LinkError;
use crate::layout::Layout;
use crate::object::{BR_OP, Item, LDA_OP, Object, Table};

/// The 8-bit signed range of a `BR` offset.
const BR_MIN: i64 = -128;
const BR_MAX: i64 = 127;
/// The largest `LDA` value.
const LDA_MAX: u32 = 0xFFFF;

struct Patcher<'a> {
    objects: &'a [Object],
    table: &'a Table,
    layout: &'a Layout,
    overflows: Vec<LinkError>,
}

impl Patcher<'_> {
    fn addr(&self, from: usize, symbol: u32) -> u32 {
        self.layout.symbol(self.objects.len(), self.table, from, symbol)
    }

    /// The final value of `item` at address `p` in object `from`.
    fn word(&mut self, from: usize, p: u32, item: Item) -> u32 {
        match item {
            Item::Lit(v) => v,
            Item::Abs { s, k } => self.addr(from, s).wrapping_add(k),
            Item::Diff { s, t } => self.addr(from, s).wrapping_sub(self.addr(from, t)),
            Item::PcEnd { s } => self.addr(from, s).wrapping_sub(p + 1),
            Item::Br { s } => {
                let d = i64::from(self.addr(from, s)) - (i64::from(p) + 1);
                if !(BR_MIN..=BR_MAX).contains(&d) {
                    self.overflows.push(LinkError::Overflow(p));
                }
                BR_OP | (d as u32 & 0xFF)
            }
            Item::Lda { r, s, k } => {
                let x = self.addr(from, s).wrapping_add(k);
                if x > LDA_MAX {
                    self.overflows.push(LinkError::Overflow(p));
                }
                LDA_OP | r << 16 | (x & LDA_MAX)
            }
        }
    }
}

/// The image words from the base to the end of data, or the overflow errors in order of
/// address.
pub fn link(objects: &[Object], table: &Table, layout: &Layout) -> Result<Vec<u32>, Vec<LinkError>> {
    let mut p = Patcher {
        objects,
        table,
        layout,
        overflows: Vec::new(),
    };
    let mut image: Vec<u32> = Vec::with_capacity(layout.image_size() as usize);
    for kind in [SectionKind::Text, SectionKind::Data] {
        for (i, o) in objects.iter().enumerate() {
            let start = layout.start(i, kind);
            // The gap before this section takes its padding.
            while layout.base + (image.len() as u32) < start {
                image.push(kind.fill());
            }
            for (n, item) in o.section(kind).items.iter().enumerate() {
                let w = p.word(i, start + n as u32, *item);
                image.push(w);
            }
        }
    }
    if p.overflows.is_empty() {
        Ok(image)
    } else {
        Err(p.overflows)
    }
}
