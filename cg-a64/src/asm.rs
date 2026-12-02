//! A small assembler: instructions go in one by one, branches name
//! [`Label`]s, and [`Asm::finish`] fills in every branch offset once all
//! labels are bound.

use crate::{Error, Inst, encode};

/// A position in the code, bound once with [`Asm::bind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Label(usize);

/// Instructions with label fixups. Offsets are in instructions until
/// [`Asm::finish`] turns them into bytes.
#[derive(Default)]
pub struct Asm {
    words: Vec<u32>,
    labels: Vec<Option<usize>>,
    /// (instruction index, branch with a zero offset, target).
    fixups: Vec<(usize, Inst, Label)>,
}

/// `i` with its branch (or ADR) offset set to `off` bytes.
fn with_offset(i: Inst, off: i64) -> Option<Inst> {
    let o = i32::try_from(off).ok()?;
    Some(match i {
        Inst::B { .. } => Inst::B { offset: o },
        Inst::Bl { .. } => Inst::Bl { offset: o },
        Inst::BCond { cond, .. } => Inst::BCond { cond, offset: o },
        Inst::Cbz { nz, w, rt, .. } => Inst::Cbz {
            nz,
            w,
            rt,
            offset: o,
        },
        Inst::Tbz { nz, rt, bit, .. } => Inst::Tbz {
            nz,
            rt,
            bit,
            offset: o,
        },
        Inst::Adr { rd, .. } => Inst::Adr { rd, offset: o },
        _ => return None,
    })
}

impl Asm {
    pub fn new() -> Self {
        Self::default()
    }

    /// A new, unbound label.
    pub fn label(&mut self) -> Label {
        self.labels.push(None);
        Label(self.labels.len() - 1)
    }

    /// Binds `l` to the current position.
    pub fn bind(&mut self, l: Label) -> Result<(), String> {
        match &mut self.labels[l.0] {
            Some(_) => Err(format!("label {} bound twice", l.0)),
            slot => {
                *slot = Some(self.words.len());
                Ok(())
            }
        }
    }

    /// The byte offset of a bound label.
    pub fn bound(&self, l: Label) -> Option<usize> {
        self.labels[l.0].map(|i| 4 * i)
    }

    /// The byte offset of the next instruction.
    pub fn here(&self) -> usize {
        4 * self.words.len()
    }

    pub fn emit(&mut self, i: Inst) -> Result<(), String> {
        let w = encode(&i).map_err(|e: Error| format!("{e} ({i:?})"))?;
        self.words.push(w);
        Ok(())
    }

    /// A branch (B, BL, B.cond, CBZ/CBNZ, TBZ/TBNZ) or ADR to `l`; the
    /// offset in `i` is ignored.
    pub fn branch(&mut self, i: Inst, l: Label) -> Result<(), String> {
        if with_offset(i, 0).is_none() {
            return Err(format!("{i:?} takes no label"));
        }
        self.fixups.push((self.words.len(), i, l));
        self.words.push(0);
        Ok(())
    }

    /// The code, with every branch resolved.
    pub fn finish(mut self) -> Result<Vec<u8>, String> {
        for (at, i, l) in std::mem::take(&mut self.fixups) {
            let target = self.labels[l.0].ok_or_else(|| format!("label {} never bound", l.0))?;
            let off = 4 * (target as i64 - at as i64);
            let i = with_offset(i, off).ok_or("branch offset out of range")?;
            self.words[at] = encode(&i).map_err(|e| format!("{e} ({i:?})"))?;
        }
        Ok(self.words.iter().flat_map(|w| w.to_le_bytes()).collect())
    }
}
