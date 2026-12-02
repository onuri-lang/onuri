//! A static, non-PIE ELF64 executable for Linux AArch64: an R+X text
//! segment, an optional R+W data segment and PT_GNU_STACK. No dynamic
//! linking, no libc. Sections only when there are exported symbols
//! (RFC-0008 9.1): `.text`, `.symtab`, `.strtab` and `.shstrtab`, after the
//! segments and not loaded.
//!
//! Load segments are aligned to 64 KiB (the largest AArch64 Linux page
//! size), so the same file loads under 4, 16 and 64 KiB pages.

/// Segment alignment: file offset and address agree modulo this.
pub const ALIGN: u64 = 0x1_0000;
/// File offset and load address of the text segment.
pub const TEXT_OFFSET: u64 = 0x1000;
pub const TEXT_VADDR: u64 = 0x40_0000 + TEXT_OFFSET;
/// Load address of the data segment. It is fixed so that code can embed
/// data addresses (ADRP) before the text size is known.
// ponytail: a fixed address caps text at ~252 MiB; compute it from the text size if that is ever too small.
pub const DATA_VADDR: u64 = 0x1000_0000;

const EHDR: usize = 64;
const PHDR: usize = 56;
/// EM_AARCH64.
pub const MACHINE: u16 = 183;

/// Builds an executable that starts at `TEXT_VADDR + entry`. `data` is
/// mapped at `DATA_VADDR`.
pub fn write_exec(text: &[u8], data: &[u8], entry: u64) -> Result<Vec<u8>, String> {
    if entry >= text.len() as u64 {
        return Err("entry point outside text".into());
    }
    if TEXT_VADDR + text.len() as u64 > DATA_VADDR {
        return Err("text overlaps the data segment".into());
    }
    let data_off = (TEXT_OFFSET + text.len() as u64).div_ceil(ALIGN) * ALIGN;
    // (type, flags, offset, vaddr, size). The text segment loads from file
    // offset 0 so the ELF and program headers are mapped too (AT_PHDR).
    let mut phdrs = vec![(
        1u32,
        5u32,
        0,
        TEXT_VADDR - TEXT_OFFSET,
        TEXT_OFFSET + text.len() as u64,
    )];
    if !data.is_empty() {
        phdrs.push((1, 6, data_off, DATA_VADDR, data.len() as u64));
    }
    phdrs.push((0x6474_E551, 6, 0, 0, 0)); // PT_GNU_STACK, RW: no exec stack

    let mut f = Vec::with_capacity(data_off as usize + data.len());
    f.extend_from_slice(b"\x7fELF\x02\x01\x01"); // 64-bit, little-endian, version 1
    f.resize(16, 0); // OS ABI System V, padding
    f.extend_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    f.extend_from_slice(&MACHINE.to_le_bytes());
    f.extend_from_slice(&1u32.to_le_bytes());
    f.extend_from_slice(&(TEXT_VADDR + entry).to_le_bytes());
    f.extend_from_slice(&(EHDR as u64).to_le_bytes()); // e_phoff
    f.extend_from_slice(&0u64.to_le_bytes()); // e_shoff
    f.extend_from_slice(&0u32.to_le_bytes()); // e_flags
    for v in [EHDR, PHDR, phdrs.len(), 0, 0, 0] {
        // ehsize, phentsize, phnum, shentsize, shnum, shstrndx
        f.extend_from_slice(&(v as u16).to_le_bytes());
    }
    for (ty, flags, off, vaddr, size) in phdrs {
        f.extend_from_slice(&ty.to_le_bytes());
        f.extend_from_slice(&flags.to_le_bytes());
        for v in [off, vaddr, vaddr, size, size] {
            f.extend_from_slice(&v.to_le_bytes());
        }
        f.extend_from_slice(&(if ty == 1 { ALIGN } else { 16 }).to_le_bytes());
    }
    f.resize(TEXT_OFFSET as usize, 0);
    f.extend_from_slice(text);
    if !data.is_empty() {
        f.resize(data_off as usize, 0);
        f.extend_from_slice(data);
    }
    Ok(f)
}

/// [`write_exec`] plus a symbol table naming each `(symbol, text offset)`
/// as a global function (RFC-0008 9.1: exports keep their symbol).
pub fn write_exec_with_symbols(
    text: &[u8],
    data: &[u8],
    entry: u64,
    syms: &[(String, u64)],
) -> Result<Vec<u8>, String> {
    let mut f = write_exec(text, data, entry)?;
    if syms.is_empty() {
        return Ok(f);
    }
    let mut strtab = vec![0u8];
    let mut symtab = vec![0u8; 24]; // the null symbol
    for (name, off) in syms {
        if *off >= text.len() as u64 {
            return Err("symbol outside text".into());
        }
        symtab.extend_from_slice(&(strtab.len() as u32).to_le_bytes());
        strtab.extend_from_slice(name.as_bytes());
        strtab.push(0);
        symtab.push(0x12); // STB_GLOBAL, STT_FUNC
        symtab.push(0); // STV_DEFAULT
        symtab.extend_from_slice(&1u16.to_le_bytes()); // .text
        symtab.extend_from_slice(&(TEXT_VADDR + off).to_le_bytes());
        symtab.extend_from_slice(&0u64.to_le_bytes());
    }
    let shstrtab = b"\0.text\0.symtab\0.strtab\0.shstrtab\0";
    let pad8 = |f: &mut Vec<u8>| f.resize(f.len().div_ceil(8) * 8, 0);
    pad8(&mut f);
    let symtab_off = f.len() as u64;
    f.extend_from_slice(&symtab);
    let strtab_off = f.len() as u64;
    f.extend_from_slice(&strtab);
    let shstr_off = f.len() as u64;
    f.extend_from_slice(shstrtab);
    pad8(&mut f);
    let shoff = f.len() as u64;
    // name, type, flags, addr, offset, size, link, info, align, entsize
    let t = text.len() as u64;
    let shdrs: [[u64; 10]; 5] = [
        [0; 10],
        [1, 1, 6, TEXT_VADDR, TEXT_OFFSET, t, 0, 0, 16, 0],
        [7, 2, 0, 0, symtab_off, symtab.len() as u64, 3, 1, 8, 24],
        [15, 3, 0, 0, strtab_off, strtab.len() as u64, 0, 0, 1, 0],
        [23, 3, 0, 0, shstr_off, shstrtab.len() as u64, 0, 0, 1, 0],
    ];
    for sh in shdrs {
        for (k, v) in sh.into_iter().enumerate() {
            // sh_name, sh_type, sh_link and sh_info are 32-bit.
            if matches!(k, 0 | 1 | 6 | 7) {
                f.extend_from_slice(&(v as u32).to_le_bytes());
            } else {
                f.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    f[40..48].copy_from_slice(&shoff.to_le_bytes()); // e_shoff
    f[58..60].copy_from_slice(&64u16.to_le_bytes()); // e_shentsize
    f[60..62].copy_from_slice(&5u16.to_le_bytes()); // e_shnum
    f[62..64].copy_from_slice(&4u16.to_le_bytes()); // e_shstrndx
    Ok(f)
}

/// The global function symbols of an ELF64 file: (name, value).
pub fn symbols(f: &[u8]) -> Vec<(String, u64)> {
    let u16_at = |at: usize| u16::from_le_bytes(f[at..at + 2].try_into().unwrap()) as usize;
    let u32_at = |at: usize| u32::from_le_bytes(f[at..at + 4].try_into().unwrap()) as usize;
    let u64_at = |at: usize| u64::from_le_bytes(f[at..at + 8].try_into().unwrap());
    let (shoff, shnum) = (u64_at(40) as usize, u16_at(60));
    let sh = |i: usize| shoff + 64 * i;
    let mut out = Vec::new();
    for i in 0..shnum {
        if u32_at(sh(i) + 4) != 2 {
            continue; // not SHT_SYMTAB
        }
        let (off, size) = (u64_at(sh(i) + 24) as usize, u64_at(sh(i) + 32) as usize);
        let str_off = u64_at(sh(u32_at(sh(i) + 40)) + 24) as usize;
        for s in (off..off + size).step_by(24).skip(1) {
            let name = &f[str_off + u32_at(s)..];
            let end = name.iter().position(|&b| b == 0).unwrap();
            out.push((
                String::from_utf8_lossy(&name[..end]).into_owned(),
                u64_at(s + 8),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16_at(f: &[u8], at: usize) -> u16 {
        u16::from_le_bytes(f[at..at + 2].try_into().unwrap())
    }
    fn u64_at(f: &[u8], at: usize) -> u64 {
        u64::from_le_bytes(f[at..at + 8].try_into().unwrap())
    }

    #[test]
    fn header_and_segments() {
        let text = [0u8; 40];
        let f = write_exec(&text, b"data", 8).unwrap();
        assert_eq!(&f[..4], b"\x7fELF");
        assert_eq!(u16_at(&f, 16), 2); // ET_EXEC
        assert_eq!(u16_at(&f, 18), MACHINE);
        assert_eq!(u64_at(&f, 24), TEXT_VADDR + 8);
        assert_eq!(u16_at(&f, 56), 3); // text, data, GNU_STACK
        // Each load segment: offset congruent to its address modulo the alignment.
        for i in 0..2 {
            let h = 64 + 56 * i;
            let (off, vaddr, align) = (u64_at(&f, h + 8), u64_at(&f, h + 16), u64_at(&f, h + 48));
            assert_eq!(align, ALIGN);
            assert_eq!(off % ALIGN, vaddr % ALIGN);
        }
        assert_eq!(&f[f.len() - 4..], b"data");
        assert!(write_exec(&text, b"", 40).is_err());
    }

    #[test]
    fn exported_symbols_parse_back() {
        let text = [0u8; 32];
        let syms = [("Java_App_init".to_string(), 4), ("kernel".to_string(), 16)];
        let f = write_exec_with_symbols(&text, b"", 0, &syms).unwrap();
        assert_eq!(
            symbols(&f),
            vec![
                ("Java_App_init".to_string(), TEXT_VADDR + 4),
                ("kernel".to_string(), TEXT_VADDR + 16)
            ]
        );
        let plain = write_exec(&text, b"", 0).unwrap();
        assert_eq!(write_exec_with_symbols(&text, b"", 0, &[]).unwrap(), plain);
    }
}
