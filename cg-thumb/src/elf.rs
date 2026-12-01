//! Bare-metal image: vector table + code, as flat bytes or an ELF32 file.
//!
//! Default memory map: QEMU `mps2-an385` (Cortex-M3). Code runs from
//! SSRAM1 at 0x0000_0000 and the stack sits at the bottom of SSRAM2 at
//! 0x2000_0000 (see `lower` for the RAM layout).
//! [`FLASH_BASE`] and [`INITIAL_SP`] also fit `lm3s6965evb` (flash at 0,
//! 64 KiB SRAM at 0x2000_0000), so the same image runs on both boards:
//!
//! ```text
//! qemu-system-arm -M mps2-an385 -nographic -kernel image.elf
//! ```
//!
//! Layout at `base`: word 0 initial SP, word 1 reset, words 2..16 system
//! exceptions, then `irq_count` IRQ vectors, then the code. Every handler
//! address has the Thumb bit set.

use crate::{Code, Error, Label};

/// Load address of the image (vector table at reset, VTOR = 0).
pub const FLASH_BASE: u32 = 0x0000_0000;
/// Top of the stack: 28 KiB above the start of SRAM, which is the stack
/// limit (`lower::RAM_BASE`); the globals sit above it.
pub const INITIAL_SP: u32 = 0x2000_7000;

/// Vector table contents.
#[derive(Clone, Debug)]
pub struct Vectors {
    pub initial_sp: u32,
    pub reset: Label,
    /// Handler for every exception without an entry in `handlers`.
    pub default: Label,
    /// (exception number, handler): 2 NMI, 3 HardFault, 4 MemManage,
    /// 5 BusFault, 6 UsageFault, 11 SVCall, 12 DebugMonitor, 14 PendSV,
    /// 15 SysTick, 16 + n for IRQ n.
    pub handlers: Vec<(u32, Label)>,
    pub irq_count: u32,
}

/// Most IRQ vectors ARMv7-M allows.
pub const MAX_IRQS: u32 = 496;

/// Alignment VTOR needs for a table of `16 + irq_count` entries: its size
/// rounded up to a power of two, at least 128 bytes.
pub fn table_align(irq_count: u32) -> u32 {
    (4 * (16 + irq_count.min(MAX_IRQS)))
        .next_power_of_two()
        .max(128)
}

/// Vector table followed by `code`, to be placed at `base`.
///
/// `base` must be aligned as [`table_align`] says, so that VTOR can point
/// at it. The boards we target start with VTOR = 0, so only base 0 (the
/// default) is usable as a reset image; another base needs a boot stage
/// that sets VTOR.
pub fn flash(base: u32, v: &Vectors, code: &Code) -> Result<Vec<u8>, Error> {
    if v.irq_count > MAX_IRQS {
        return Err(Error::BadVector(16 + v.irq_count));
    }
    if !base.is_multiple_of(table_align(v.irq_count)) {
        return Err(Error::BadImm(base));
    }
    let n = 16 + v.irq_count;
    let code_at = base.checked_add(4 * n).ok_or(Error::BadImm(base))?;
    let end = u32::try_from(code.bytes.len())
        .ok()
        .and_then(|len| code_at.checked_add(len));
    if end.is_none() {
        return Err(Error::BadImm(base));
    }
    let addr = |l: Label| {
        code.offset(l)
            .map(|o| (code_at + o) | 1)
            .ok_or(Error::UnboundLabel(l))
    };
    let reserved = |e: u32| matches!(e, 7..=10 | 13);
    let mut table = vec![0u32; n as usize];
    table[0] = v.initial_sp;
    table[1] = addr(v.reset)?;
    let default = addr(v.default)?;
    for e in (2..n).filter(|&e| !reserved(e)) {
        table[e as usize] = default;
    }
    for &(e, l) in &v.handlers {
        if e < 2 || e >= n || reserved(e) {
            return Err(Error::BadVector(e));
        }
        table[e as usize] = addr(l)?;
    }
    let mut out: Vec<u8> = table.iter().flat_map(|w| w.to_le_bytes()).collect();
    out.extend(&code.bytes);
    Ok(out)
}

const EHSIZE: u32 = 52;
const PHENTSIZE: u32 = 32;

/// An ELF32 ARM executable with one R+X `PT_LOAD` segment holding
/// [`flash`]`(base, v, code)` at virtual = physical address `base`.
/// `e_entry` is the reset handler. No section headers.
pub fn write(base: u32, v: &Vectors, code: &Code) -> Result<Vec<u8>, Error> {
    let img = flash(base, v, code)?;
    let off = EHSIZE + PHENTSIZE;
    let entry = u32::from_le_bytes(img[4..8].try_into().unwrap());
    let mut o = Vec::with_capacity(off as usize + img.len());
    o.extend(b"\x7fELF");
    o.extend([1, 1, 1, 0]); // ELFCLASS32, little-endian, EV_CURRENT, SYSV ABI
    o.extend([0; 8]);
    let h16 = |o: &mut Vec<u8>, x: u16| o.extend(x.to_le_bytes());
    let w32 = |o: &mut Vec<u8>, x: u32| o.extend(x.to_le_bytes());
    h16(&mut o, 2); // ET_EXEC
    h16(&mut o, 40); // EM_ARM
    w32(&mut o, 1); // e_version
    w32(&mut o, entry);
    w32(&mut o, EHSIZE); // e_phoff
    w32(&mut o, 0); // e_shoff
    w32(&mut o, 0x0500_0200); // EABI v5, soft-float
    h16(&mut o, EHSIZE as u16);
    h16(&mut o, PHENTSIZE as u16);
    h16(&mut o, 1); // e_phnum
    h16(&mut o, 40); // e_shentsize
    h16(&mut o, 0); // e_shnum
    h16(&mut o, 0); // e_shstrndx
    for x in [1, off, base, base, img.len() as u32, img.len() as u32, 5, 4] {
        // PT_LOAD, offset, vaddr, paddr, filesz, memsz, R+X, align
        w32(&mut o, x);
    }
    o.extend(img);
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Asm, Cond, Inst, Reg};

    fn u16_at(b: &[u8], o: usize) -> u16 {
        u16::from_le_bytes([b[o], b[o + 1]])
    }
    fn u32_at(b: &[u8], o: usize) -> u32 {
        u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
    }

    /// reset: cpsid i; b .   fault: udf #0   irq: bx lr
    fn program() -> (Code, Label, Label, Label) {
        let mut a = Asm::new();
        let (reset, fault, irq) = (a.label(), a.label(), a.label());
        a.bind(reset);
        a.inst(Inst::Cpsid);
        a.b(Cond::Al, reset);
        a.bind(fault);
        a.inst(Inst::Udf(0));
        a.bind(irq);
        a.inst(Inst::Bx { rm: Reg::LR });
        (a.finish().unwrap(), reset, fault, irq)
    }

    fn vectors(reset: Label, fault: Label, handlers: Vec<(u32, Label)>) -> Vectors {
        Vectors {
            initial_sp: INITIAL_SP,
            reset,
            default: fault,
            handlers,
            irq_count: 2,
        }
    }

    #[test]
    fn parses_back() {
        let (code, reset, fault, irq) = program();
        let v = vectors(reset, fault, vec![(17, irq)]);
        let elf = write(FLASH_BASE, &v, &code).unwrap();
        let img = flash(FLASH_BASE, &v, &code).unwrap();

        // ELF header
        assert_eq!(&elf[..4], b"\x7fELF");
        assert_eq!(elf[4..7], [1, 1, 1]); // 32-bit, little-endian, version 1
        assert_eq!(u16_at(&elf, 16), 2); // ET_EXEC
        assert_eq!(u16_at(&elf, 18), 40); // EM_ARM
        assert_eq!(u32_at(&elf, 20), 1);
        let entry = u32_at(&elf, 24);
        let phoff = u32_at(&elf, 28) as usize;
        assert_eq!(u32_at(&elf, 32), 0); // no section headers
        assert_eq!(u32_at(&elf, 36) >> 24, 5); // EABI version 5
        assert_eq!(u16_at(&elf, 40), 52);
        assert_eq!(u16_at(&elf, 42), 32);
        assert_eq!(u16_at(&elf, 44), 1);
        assert_eq!(u16_at(&elf, 48), 0);

        // Program header
        let ph = |i: usize| u32_at(&elf, phoff + 4 * i);
        assert_eq!(ph(0), 1); // PT_LOAD
        let (off, vaddr, paddr, filesz, memsz, flags, align) =
            (ph(1), ph(2), ph(3), ph(4), ph(5), ph(6), ph(7));
        assert_eq!((vaddr, paddr), (FLASH_BASE, FLASH_BASE));
        assert_eq!((filesz, memsz), (img.len() as u32, img.len() as u32));
        assert_eq!(flags, 5); // R+X
        assert_eq!(off % align, vaddr % align);
        assert_eq!(elf.len(), (off + filesz) as usize);
        let seg = &elf[off as usize..];
        assert_eq!(seg, img);

        // Vector table: 16 system entries + 2 IRQs, code right after.
        let code_at = 4 * 18;
        let vec = |i: usize| u32_at(seg, 4 * i);
        assert_eq!(vec(0), INITIAL_SP);
        assert_eq!(vec(1), code_at | 1);
        assert_eq!(entry, vec(1));
        let fault_at = (code_at + code.offset(fault).unwrap()) | 1;
        for e in [2, 3, 4, 5, 6, 11, 12, 14, 15, 16] {
            assert_eq!(vec(e), fault_at, "exception {e}");
        }
        for e in [7, 8, 9, 10, 13] {
            assert_eq!(vec(e), 0, "reserved {e}");
        }
        assert_eq!(vec(17), (code_at + code.offset(irq).unwrap()) | 1);
        assert_eq!(&seg[code_at as usize..], code.bytes);
        // Reset handler starts with CPSID i.
        assert_eq!(u16_at(seg, code_at as usize), 0xB672);
    }

    #[test]
    fn other_base() {
        let (code, reset, fault, _) = program();
        let elf = write(0x0800_0000, &vectors(reset, fault, vec![]), &code).unwrap();
        assert_eq!(u32_at(&elf, 52 + 8), 0x0800_0000);
        assert_eq!(u32_at(&elf, 24), (0x0800_0000 + 4 * 18) | 1);
    }

    #[test]
    fn rejects_bad_tables() {
        let (code, reset, fault, irq) = program();
        for e in [0, 1, 7, 13, 18] {
            assert_eq!(
                flash(0, &vectors(reset, fault, vec![(e, irq)]), &code),
                Err(Error::BadVector(e))
            );
        }
        assert_eq!(
            flash(2, &vectors(reset, fault, vec![]), &code),
            Err(Error::BadImm(2))
        );
        // 18 vectors = 72 bytes: VTOR needs 128-byte alignment.
        assert_eq!(
            flash(64, &vectors(reset, fault, vec![]), &code),
            Err(Error::BadImm(64))
        );
        let mut big = vectors(reset, fault, vec![]);
        big.irq_count = 16; // 128-byte table: ends past 4 GiB
        assert_eq!(
            flash(0xFFFF_FF80, &big, &code),
            Err(Error::BadImm(0xFFFF_FF80))
        );
        big.irq_count = MAX_IRQS + 1;
        assert_eq!(flash(0, &big, &code), Err(Error::BadVector(16 + 497)));
        big.irq_count = MAX_IRQS;
        assert_eq!(
            flash(0, &big, &code).unwrap().len(),
            4 * 512 + code.bytes.len()
        );
        assert_eq!(
            (table_align(2), table_align(48), table_align(49)),
            (128, 256, 512)
        );
        let mut a = Asm::new();
        let missing = a.label();
        let empty = a.finish().unwrap();
        assert_eq!(
            write(0, &vectors(missing, missing, vec![]), &empty),
            Err(Error::UnboundLabel(missing))
        );
    }
}
