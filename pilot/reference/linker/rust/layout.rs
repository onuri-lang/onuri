//! Layout: places every section of every object, text first, then data, then bss.

use crate::directive::SectionKind;
use crate::object::Object;
use crate::symbols::{Target, resolve};

/// The most words the image may have.
pub const MAX_IMAGE: u32 = 160;

pub struct Layout {
    pub base: u32,
    /// Placed address of each object's sections, by section index.
    pub starts: Vec<[u32; 3]>,
    /// Where object 0's text, data and bss are placed (the base if there is no object).
    pub first: [u32; 3],
    /// The end of the last data section: the image ends here.
    pub data_end: u32,
    /// The counter after the last bss section.
    pub end: u32,
}

fn round_up(x: u32, align: u32) -> u32 {
    x.div_ceil(align) * align
}

impl Layout {
    pub fn new(base: u32, objects: &[Object]) -> Layout {
        let mut starts = vec![[0u32; 3]; objects.len()];
        let mut first = [base; 3];
        let mut data_end = base;
        let mut at = base;
        for kind in SectionKind::ALL {
            for (i, o) in objects.iter().enumerate() {
                let sec = o.section(kind);
                at = round_up(at, sec.align);
                starts[i][kind.index()] = at;
                if i == 0 {
                    first[kind.index()] = at;
                }
                at += sec.size;
            }
            if kind == SectionKind::Data {
                data_end = at;
            }
        }
        Layout {
            base,
            starts,
            first,
            data_end,
            end: at,
        }
    }

    /// The number of image words.
    pub fn image_size(&self) -> u32 {
        self.data_end - self.base
    }

    pub fn start(&self, object: usize, kind: SectionKind) -> u32 {
        self.starts[object][kind.index()]
    }

    pub fn address_of(&self, t: Target) -> u32 {
        self.start(t.object, t.section) + t.offset
    }

    /// The linked address of `symbol` as object `from` sees it (resolved before).
    pub fn symbol(&self, objects: &[Object], from: usize, symbol: u32) -> u32 {
        let t = resolve(objects, from, symbol).expect("every reference is resolved");
        self.address_of(t)
    }

    /// The global symbols as (address, symbol), by address, then symbol.
    pub fn symbol_map(&self, objects: &[Object]) -> Vec<(u32, u32)> {
        let mut map: Vec<(u32, u32)> = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            for d in o.definitions.iter().filter(|d| d.global) {
                map.push((self.start(i, d.section) + d.offset, d.symbol));
            }
        }
        map.sort_unstable();
        map
    }
}
