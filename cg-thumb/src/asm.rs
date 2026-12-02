//! Assembler: instructions plus label branches and literal pools.

use crate::Error;
use crate::inst::{self, Cond, Inst, Reg, try_encode};

/// A code position. Create with [`Asm::label`], place with [`Asm::bind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label(pub usize);

enum Item {
    Inst(Inst),
    B(Cond, Label),
    Bl(Label),
    /// LDR rt, =value: pool index, entry index.
    Lit(Reg, usize, usize),
    Bind(Label),
    Pool(usize),
    Data(Vec<u8>),
}

/// Builds a code blob. Branches to labels start in their 16-bit form and
/// grow to 32 bits only when the target is out of range. `LDR rt, =value`
/// literals go into the next pool: one placed by [`Asm::pool`] or the final
/// one after the last instruction.
///
/// The blob must be loaded at a 4-byte aligned address (literal pools are
/// word aligned relative to its start).
#[derive(Default)]
pub struct Asm {
    items: Vec<Item>,
    labels: usize,
    pools: Vec<Vec<u32>>,
    err: Option<Error>,
}

/// Assembled code and the offset of every bound label within it.
#[derive(Debug)]
pub struct Code {
    pub bytes: Vec<u8>,
    labels: Vec<Option<u32>>,
}

impl Code {
    /// Byte offset of `l` from the start of the code, if `l` was bound.
    pub fn offset(&self, l: Label) -> Option<u32> {
        self.labels.get(l.0).copied().flatten()
    }

    /// How many labels the assembler created, bound or not.
    pub fn label_count(&self) -> usize {
        self.labels.len()
    }
}

impl Asm {
    pub fn new() -> Self {
        Self {
            pools: vec![vec![]],
            ..Self::default()
        }
    }

    /// A fresh, unbound label.
    pub fn label(&mut self) -> Label {
        self.labels += 1;
        Label(self.labels - 1)
    }

    /// Binds `l` to the current position. Binding twice is an error that
    /// [`Asm::finish`] reports.
    pub fn bind(&mut self, l: Label) {
        if self
            .items
            .iter()
            .any(|i| matches!(i, Item::Bind(x) if *x == l))
        {
            self.err.get_or_insert(Error::LabelRebound(l));
        }
        self.items.push(Item::Bind(l));
    }

    /// Emits one instruction. Encoding errors are reported by [`Asm::finish`].
    pub fn inst(&mut self, i: Inst) {
        self.items.push(Item::Inst(i));
    }

    /// Raw bytes, padded with zeros to an even length. Execution must not
    /// fall through into them.
    pub fn data(&mut self, bytes: &[u8]) {
        let mut d = bytes.to_vec();
        d.resize(d.len().next_multiple_of(2), 0);
        self.items.push(Item::Data(d));
    }

    /// `B<cond> l` (`Cond::Al` for an unconditional branch).
    pub fn b(&mut self, cond: Cond, l: Label) {
        self.items.push(Item::B(cond, l));
    }

    /// `BL l`.
    pub fn bl(&mut self, l: Label) {
        self.items.push(Item::Bl(l));
    }

    /// `LDR rt, =value`: loads a 32-bit constant from the next literal pool
    /// (16-bit form when `rt` is low and the pool is under 1 KiB ahead,
    /// otherwise 32-bit, ±4 KiB).
    pub fn ldr_lit(&mut self, rt: Reg, value: u32) {
        let p = self.pools.len() - 1;
        let pool = &mut self.pools[p];
        let e = pool.iter().position(|&v| v == value).unwrap_or_else(|| {
            pool.push(value);
            pool.len() - 1
        });
        self.items.push(Item::Lit(rt, p, e));
    }

    /// Places the pending literals here. Execution must not fall through
    /// into the pool; put it after an unconditional branch or return.
    pub fn pool(&mut self) {
        self.items.push(Item::Pool(self.pools.len() - 1));
        self.pools.push(vec![]);
    }

    /// The input of [`Asm::finish`] as words, for the Onuri encoder
    /// (`selfhost/thumb2`), which must turn them into the same [`Code`]:
    ///
    /// ```text
    /// labels
    /// pools  (len value*)*           every pool, the pending one last
    /// items  item*
    /// item = 0 inst[7]               crate::inst::to_words
    ///      | 1 cond label            B<cond> label
    ///      | 2 label                 BL label
    ///      | 3 rt pool entry         LDR rt, =pools[pool][entry]
    ///      | 4 label                 bind
    ///      | 5 pool                  place a pool
    ///      | 6 len word*             raw bytes (len even), 4 per word, little-endian
    /// ```
    ///
    /// The final pool that `finish` places after the last item is not an item.
    pub fn to_words(&self) -> Vec<u32> {
        let mut w = vec![self.labels as u32, self.pools.len() as u32];
        for p in &self.pools {
            w.push(p.len() as u32);
            w.extend(p);
        }
        w.push(self.items.len() as u32);
        for it in &self.items {
            match it {
                Item::Inst(i) => {
                    w.push(0);
                    w.extend(inst::to_words(i));
                }
                Item::B(c, l) => w.extend([1, *c as u32, l.0 as u32]),
                Item::Bl(l) => w.extend([2, l.0 as u32]),
                Item::Lit(rt, p, e) => w.extend([3, rt.0 as u32, *p as u32, *e as u32]),
                Item::Bind(l) => w.extend([4, l.0 as u32]),
                Item::Pool(p) => w.extend([5, *p as u32]),
                Item::Data(d) => {
                    w.extend([6, d.len() as u32]);
                    w.extend(
                        d.chunks(4)
                            .map(|c| c.iter().rev().fold(0u32, |acc, &b| acc << 8 | u32::from(b))),
                    );
                }
            }
        }
        w
    }

    /// Lays out the code, resolves labels and literals, and encodes it.
    pub fn finish(mut self) -> Result<Code, Error> {
        if let Some(e) = self.err {
            return Err(e);
        }
        self.items.push(Item::Pool(self.pools.len() - 1));
        let enc: Vec<Vec<u8>> = self
            .items
            .iter()
            .map(|i| match i {
                Item::Inst(i) => try_encode(i),
                _ => Ok(vec![]),
            })
            .collect::<Result<_, _>>()?;

        // Relaxation: widen any short form whose target is out of range and
        // lay out again. Forms only ever grow, so this terminates.
        let mut wide = vec![false; self.items.len()];
        let lay = loop {
            let lay = self.layout(&enc, &wide);
            let mut changed = false;
            for (k, it) in self.items.iter().enumerate() {
                if !wide[k] && self.encode_item(it, &lay, k, false)?.is_err() {
                    wide[k] = true;
                    changed = true;
                }
            }
            if !changed {
                break lay;
            }
        };

        let mut bytes = Vec::with_capacity(lay.end as usize);
        for (k, it) in self.items.iter().enumerate() {
            match it {
                Item::Inst(_) => bytes.extend(&enc[k]),
                Item::Data(d) => bytes.extend(d),
                Item::Pool(p) if !self.pools[*p].is_empty() => {
                    if bytes.len() % 4 != 0 {
                        bytes.extend(inst::encode(&Inst::Nop));
                    }
                    for v in &self.pools[*p] {
                        bytes.extend(v.to_le_bytes());
                    }
                }
                Item::B(..) | Item::Bl(_) | Item::Lit(..) => {
                    bytes.extend(self.encode_item(it, &lay, k, wide[k])??)
                }
                _ => {}
            }
        }
        Ok(Code {
            bytes,
            labels: lay.labels,
        })
    }

    /// Encodes a branch or literal load at its laid-out address. The outer
    /// error is an unbound label; the inner one an out-of-range offset.
    #[allow(clippy::type_complexity)]
    fn encode_item(
        &self,
        it: &Item,
        lay: &Layout,
        k: usize,
        wide: bool,
    ) -> Result<Result<Vec<u8>, Error>, Error> {
        let pc = lay.addr[k] as i32 + 4;
        let target = |l: Label| {
            lay.labels[l.0]
                .map(|a| a as i32 - pc)
                .ok_or(Error::UnboundLabel(l))
        };
        Ok(match *it {
            Item::B(c, l) => inst::branch(c, target(l)?, wide),
            Item::Bl(l) => try_encode(&Inst::Bl { offset: target(l)? }),
            Item::Lit(rt, p, e) => {
                inst::ldr_lit(rt, (lay.pools[p] + 4 * e as u32) as i32 - (pc & !3), wide)
            }
            _ => Ok(vec![]),
        })
    }

    fn layout(&self, enc: &[Vec<u8>], wide: &[bool]) -> Layout {
        let mut lay = Layout {
            addr: vec![],
            labels: vec![None; self.labels],
            pools: vec![0; self.pools.len()],
            end: 0,
        };
        let mut a = 0u32;
        for (k, it) in self.items.iter().enumerate() {
            lay.addr.push(a);
            a += match it {
                Item::Inst(_) => enc[k].len() as u32,
                Item::B(..) | Item::Lit(..) => 2 + 2 * wide[k] as u32,
                Item::Bl(_) => 4,
                Item::Data(d) => d.len() as u32,
                Item::Bind(l) => {
                    lay.labels[l.0] = Some(a);
                    0
                }
                Item::Pool(p) if self.pools[*p].is_empty() => 0,
                Item::Pool(p) => {
                    let pad = a % 4;
                    lay.pools[*p] = a + pad;
                    pad + 4 * self.pools[*p].len() as u32
                }
            };
        }
        lay.end = a;
        lay
    }
}

struct Layout {
    addr: Vec<u32>,
    labels: Vec<Option<u32>>,
    pools: Vec<u32>,
    end: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inst::Operand;

    fn movw() -> Inst {
        Inst::Movw {
            rd: Reg::R0,
            imm: 1,
        }
    }

    #[test]
    fn short_branches_both_directions() {
        let mut a = Asm::new();
        let (back, fwd) = (a.label(), a.label());
        a.bind(back);
        a.inst(Inst::Nop);
        a.b(Cond::Al, back); // at 2: -6 -> e7fd
        a.b(Cond::Eq, fwd); // at 4: 0 -> d000
        a.inst(Inst::Nop);
        a.bind(fwd);
        a.inst(Inst::Bx { rm: Reg::LR });
        let c = a.finish().unwrap();
        assert_eq!(
            c.bytes,
            [0x00, 0xbf, 0xfd, 0xe7, 0x00, 0xd0, 0x00, 0xbf, 0x70, 0x47]
        );
        assert_eq!((c.offset(back), c.offset(fwd)), (Some(0), Some(8)));
    }

    #[test]
    fn bl_to_label() {
        let mut a = Asm::new();
        let f = a.label();
        a.bl(f);
        a.inst(Inst::Nop);
        a.bind(f);
        a.inst(Inst::Bx { rm: Reg::LR });
        let c = a.finish().unwrap();
        assert_eq!(c.bytes[..4], try_encode(&Inst::Bl { offset: 2 }).unwrap());
    }

    #[test]
    fn relaxation_cascades() {
        let mut a = Asm::new();
        let (t, u) = (a.label(), a.label());
        a.b(Cond::Eq, t); // 254 ahead while both are short: fits, until `b u` grows
        a.b(Cond::Al, u); // > 2 KiB ahead: must grow
        for _ in 0..127 {
            a.inst(Inst::Nop);
        }
        a.bind(t);
        for _ in 0..1100 {
            a.inst(Inst::Nop);
        }
        a.bind(u);
        let c = a.finish().unwrap();
        assert_eq!(c.bytes[..4], inst::branch(Cond::Eq, 258, true).unwrap());
        assert_eq!(c.offset(t), Some(8 + 254));
        assert_eq!(
            c.bytes[4..8],
            inst::branch(Cond::Al, 254 + 2200, true).unwrap()
        );
    }

    #[test]
    fn branch_out_of_range() {
        let mut a = Asm::new();
        let t = a.label();
        a.b(Cond::Eq, t);
        for _ in 0..0x40000 {
            a.inst(movw());
        }
        a.bind(t);
        assert_eq!(a.finish().unwrap_err(), Error::BadOffset(0x10_0000));
    }

    #[test]
    fn literal_pool_at_end() {
        let mut a = Asm::new();
        a.ldr_lit(Reg::R0, 0xdead_beef);
        a.ldr_lit(Reg::R1, 0xdead_beef); // shares the entry
        a.ldr_lit(Reg::R8, 7); // high register: 32-bit form
        a.inst(Inst::Bx { rm: Reg::LR });
        let c = a.finish().unwrap();
        #[rustfmt::skip]
        assert_eq!(c.bytes, [
            0x02, 0x48, // ldr r0, [pc, #8]  (pc 4, pool at 12)
            0x02, 0x49, // ldr r1, [pc, #8]  (Align(6, 4) = 4)
            0xdf, 0xf8, 0x08, 0x80, // ldr.w r8, [pc, #8]
            0x70, 0x47, // bx lr
            0x00, 0xbf, // alignment padding
            0xef, 0xbe, 0xad, 0xde, 7, 0, 0, 0,
        ]);
    }

    #[test]
    fn explicit_pool() {
        let mut a = Asm::new();
        let over = a.label();
        a.ldr_lit(Reg::R0, 1);
        a.b(Cond::Al, over);
        a.pool();
        a.bind(over);
        a.inst(Inst::Bx { rm: Reg::LR });
        let c = a.finish().unwrap();
        assert_eq!(c.bytes, [0x00, 0x48, 0x01, 0xe0, 1, 0, 0, 0, 0x70, 0x47]);
    }

    #[test]
    fn raw_data() {
        let mut a = Asm::new();
        let after = a.label();
        a.data(&[1, 2, 3]);
        a.bind(after);
        a.ldr_lit(Reg::R0, 9);
        let c = a.finish().unwrap();
        // 1, 2, 3 + pad, ldr r0, [pc, #0] at 4 (pool at 8), then the pool.
        assert_eq!(c.offset(after), Some(4));
        assert_eq!(c.bytes, [1, 2, 3, 0, 0x00, 0x48, 0x00, 0xbf, 9, 0, 0, 0]);
    }

    #[test]
    fn literal_range() {
        let far = |n: usize| {
            let mut a = Asm::new();
            a.ldr_lit(Reg::R0, 5);
            for _ in 0..n {
                a.inst(movw());
            }
            a.finish()
        };
        assert_eq!(far(254).unwrap().bytes[..2], [0xfe, 0x48]); // 1016 ahead: short
        assert_eq!(far(600).unwrap().bytes[..2], [0xdf, 0xf8]); // > 1020: wide
        assert!(matches!(far(1100), Err(Error::BadOffset(_)))); // > 4095
    }

    #[test]
    fn label_and_encoding_errors() {
        let mut a = Asm::new();
        let l = a.label();
        a.b(Cond::Ne, l);
        assert_eq!(a.finish().unwrap_err(), Error::UnboundLabel(l));

        let mut a = Asm::new();
        let l = a.label();
        a.bind(l);
        a.bind(l);
        assert_eq!(a.finish().unwrap_err(), Error::LabelRebound(l));

        let mut a = Asm::new();
        a.inst(Inst::Mov {
            rd: Reg::R0,
            op2: Operand::Imm(0x1234_5678),
            s: false,
        });
        assert_eq!(a.finish().unwrap_err(), Error::BadImm(0x1234_5678));

        let mut a = Asm::new();
        let unused = a.label();
        assert_eq!(a.finish().unwrap().offset(unused), None);
    }
}
