//! An assembler buffer with labels for rel32 jumps and calls.

use crate::Error;
use crate::inst::{Cc, Inst, encode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Label(usize);

#[derive(Debug, Default)]
pub struct Asm {
    code: Vec<u8>,
    labels: Vec<Option<usize>>,
    /// (offset of a rel32 field, its target)
    fixups: Vec<(usize, Label)>,
}

impl Asm {
    pub fn new() -> Asm {
        Asm::default()
    }

    /// The current code offset.
    pub fn offset(&self) -> usize {
        self.code.len()
    }

    pub fn label(&mut self) -> Label {
        self.labels.push(None);
        Label(self.labels.len() - 1)
    }

    /// Binds `l` to the current offset.
    pub fn bind(&mut self, l: Label) -> Result<(), Error> {
        match self.labels.get_mut(l.0) {
            Some(slot @ None) => {
                *slot = Some(self.code.len());
                Ok(())
            }
            Some(Some(_)) => Err(Error("label bound twice")),
            None => Err(Error("label from another assembler")),
        }
    }

    pub fn emit(&mut self, inst: &Inst) -> Result<(), Error> {
        let start = self.code.len();
        encode(inst, &mut self.code).inspect_err(|_| self.code.truncate(start))
    }

    pub fn jmp(&mut self, l: Label) -> Result<(), Error> {
        self.branch(&Inst::Jmp { rel: 0 }, l)
    }

    pub fn jcc(&mut self, cc: Cc, l: Label) -> Result<(), Error> {
        self.branch(&Inst::Jcc { cc, rel: 0 }, l)
    }

    pub fn call(&mut self, l: Label) -> Result<(), Error> {
        self.branch(&Inst::Call { rel: 0 }, l)
    }

    fn branch(&mut self, inst: &Inst, l: Label) -> Result<(), Error> {
        if l.0 >= self.labels.len() {
            return Err(Error("label from another assembler"));
        }
        self.emit(inst)?;
        self.fixups.push((self.code.len() - 4, l));
        Ok(())
    }

    /// The offset a bound label stands for.
    pub fn bound(&self, l: Label) -> Option<usize> {
        self.labels.get(l.0).copied().flatten()
    }

    /// Patches every rel32 and returns the code.
    pub fn finish(mut self) -> Result<Vec<u8>, Error> {
        for &(at, l) in &self.fixups {
            let target = self.labels[l.0].ok_or(Error("label never bound"))?;
            let rel = i32::try_from(target as i64 - (at as i64 + 4))
                .map_err(|_| Error("branch out of rel32 range"))?;
            self.code[at..at + 4].copy_from_slice(&rel.to_le_bytes());
        }
        Ok(self.code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inst::{Reg, Rm, Width};

    #[test]
    fn fixes_up_forward_and_backward_labels() {
        let mut a = Asm::new();
        let (top, end, f) = (a.label(), a.label(), a.label());
        a.bind(top).unwrap();
        a.jcc(Cc::E, end).unwrap(); // 0: 0F 84 rel32, ends at 6
        a.call(f).unwrap(); // 6: E8, ends at 11
        a.jmp(top).unwrap(); // 11: E9, ends at 16
        a.bind(f).unwrap();
        a.emit(&Inst::Ret).unwrap(); // 16
        a.bind(end).unwrap(); // 17
        let code = a.finish().unwrap();
        let rel = |at: usize| i32::from_le_bytes(code[at..at + 4].try_into().unwrap());
        assert_eq!(&code[0..2], &[0x0F, 0x84]);
        assert_eq!(rel(2), 17 - 6);
        assert_eq!(code[6], 0xE8);
        assert_eq!(rel(7), 16 - 11);
        assert_eq!(code[11], 0xE9);
        assert_eq!(rel(12), -16);
        assert_eq!(code.len(), 17);
    }

    #[test]
    fn rejects_bad_labels() {
        let mut a = Asm::new();
        let l = a.label();
        a.jmp(l).unwrap();
        assert_eq!(a.finish(), Err(Error("label never bound")));

        let mut a = Asm::new();
        let l = a.label();
        a.bind(l).unwrap();
        assert_eq!(a.bind(l), Err(Error("label bound twice")));

        let mut other = Asm::new();
        let foreign = other.label();
        let mut a = Asm::new();
        assert!(a.jmp(foreign).is_err());
        assert!(a.bind(foreign).is_err());
    }

    #[test]
    fn failed_emit_leaves_no_bytes() {
        let mut a = Asm::new();
        let bad = Inst::MovImm {
            w: Width::B8,
            dst: Rm::Reg(Reg::RAX),
            imm: 1000,
        };
        assert!(a.emit(&bad).is_err());
        assert_eq!(a.offset(), 0);
    }
}
