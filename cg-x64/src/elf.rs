//! A static, non-PIE ELF64 executable for Linux x86-64: an R+X text
//! segment, an optional R+W data segment and PT_GNU_STACK. No dynamic
//! linking, no libc. Sections only when there are exported symbols
//! (RFC-0008 9.1): `.text`, `.symtab`, `.strtab` and `.shstrtab`, after
//! the segments and not loaded.

use crate::Error;

const PAGE: u64 = 0x1000;
/// File offset and load address of the text segment.
pub const TEXT_OFFSET: u64 = PAGE;
pub const TEXT_VADDR: u64 = 0x40_0000 + TEXT_OFFSET;
/// Load address of the data segment. It is fixed so that code can embed
/// data addresses before the text size is known.
// ponytail: fixed address caps text at ~252 MiB; compute it from the text size if that is ever too small.
pub const DATA_VADDR: u64 = 0x1000_0000;

const EHDR: usize = 64;
const PHDR: usize = 56;

fn align(n: u64) -> u64 {
    n.div_ceil(PAGE) * PAGE
}

/// Builds an executable that starts at `TEXT_VADDR + entry`. `data` is
/// mapped at `DATA_VADDR`.
pub fn write_exec(text: &[u8], data: &[u8], entry: u64) -> Result<Vec<u8>, Error> {
    if entry >= text.len() as u64 {
        return Err(Error("entry point outside text"));
    }
    let data_off = align(TEXT_OFFSET + text.len() as u64);
    if TEXT_VADDR + text.len() as u64 > DATA_VADDR {
        return Err(Error("text overlaps the data segment"));
    }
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
    f.extend_from_slice(&0x3Eu16.to_le_bytes()); // EM_X86_64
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
        f.extend_from_slice(&(if ty == 1 { PAGE } else { 16 }).to_le_bytes());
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
) -> Result<Vec<u8>, Error> {
    let mut f = write_exec(text, data, entry)?;
    if syms.is_empty() {
        return Ok(f);
    }
    let mut strtab = vec![0u8];
    let mut symtab = vec![0u8; 24]; // the null symbol
    for (name, off) in syms {
        if *off >= text.len() as u64 {
            return Err(Error("symbol outside text"));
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
    fn u32_at(f: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(f[at..at + 4].try_into().unwrap())
    }
    fn u64_at(f: &[u8], at: usize) -> u64 {
        u64::from_le_bytes(f[at..at + 8].try_into().unwrap())
    }

    #[test]
    fn exported_symbols_parse_back() {
        let text = [0x90; 32];
        let syms = [("Java_App_init".to_string(), 4), ("kernel".to_string(), 16)];
        let f = write_exec_with_symbols(&text, b"", 0, &syms).unwrap();
        let plain = write_exec(&text, b"", 0).unwrap();
        assert_eq!(&f[..40], &plain[..40]);
        assert_eq!(&f[64..plain.len()], &plain[64..]);
        assert_eq!(u16_at(&f, 60), 5);
        assert_eq!(
            symbols(&f),
            vec![
                ("Java_App_init".to_string(), TEXT_VADDR + 4),
                ("kernel".to_string(), TEXT_VADDR + 16)
            ]
        );
        assert_eq!(write_exec_with_symbols(&text, b"", 0, &[]).unwrap(), plain);
    }

    #[test]
    fn header_parses_back() {
        let text = [0x90, 0x90, 0x0F, 0x05];
        let data = b"hi";
        let f = write_exec(&text, data, 2).unwrap();
        assert_eq!(&f[..7], b"\x7fELF\x02\x01\x01");
        assert_eq!(u16_at(&f, 16), 2); // ET_EXEC
        assert_eq!(u16_at(&f, 18), 0x3E); // EM_X86_64
        assert_eq!(u64_at(&f, 24), TEXT_VADDR + 2); // e_entry
        assert_eq!(u64_at(&f, 32), 64); // e_phoff
        assert_eq!(u16_at(&f, 52), 64); // e_ehsize
        assert_eq!(u16_at(&f, 54), 56); // e_phentsize
        assert_eq!(u16_at(&f, 56), 3); // e_phnum
        assert_eq!(u16_at(&f, 60), 0); // e_shnum

        // (type, flags, offset, vaddr, filesz, memsz)
        let ph = |i: usize| {
            let p = 64 + 56 * i;
            (
                u32_at(&f, p),
                u32_at(&f, p + 4),
                u64_at(&f, p + 8),
                u64_at(&f, p + 16),
                u64_at(&f, p + 32),
                u64_at(&f, p + 40),
            )
        };
        assert_eq!(ph(0), (1, 5, 0, TEXT_VADDR - TEXT_OFFSET, 0x1004, 0x1004));
        assert_eq!(u16_at(&f, 58), 0); // e_shentsize: no section headers
        assert_eq!(ph(1), (1, 6, 0x2000, DATA_VADDR, 2, 2));
        assert_eq!(ph(2).0, 0x6474_E551);
        for i in 0..2 {
            let (_, _, off, vaddr, ..) = ph(i);
            assert_eq!(off % PAGE, vaddr % PAGE, "segment {i} misaligned");
        }
        assert_eq!(&f[0x1000..0x1004], &text);
        assert_eq!(&f[0x2000..], data);
    }

    #[test]
    fn omits_empty_data_segment() {
        let f = write_exec(&[0xC3], &[], 0).unwrap();
        assert_eq!(u16_at(&f, 56), 2);
        assert_eq!(f.len(), 0x1001);
    }

    #[test]
    fn rejects_bad_layouts() {
        assert!(write_exec(&[0xC3], &[], 1).is_err());
        assert!(write_exec(&[], &[], 0).is_err());
        let huge = vec![0u8; (DATA_VADDR - TEXT_VADDR + 1) as usize];
        assert!(write_exec(&huge, &[], 0).is_err());
    }
}

/// Native-execution tests: build ELF programs, run them, check exit status
/// and output. CI runs them with `cargo test -p cg-x64 native`.
#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod native {
    use super::*;
    use crate::Asm;
    use crate::inst::{AluOp, Cc, Fp, Inst, Mem, Reg, Rm, SseOp, UnOp, Width::*, XRm, Xmm};
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    /// Writes, runs and deletes one program; returns (exit code, stdout).
    fn run(name: &str, text: &[u8], data: &[u8]) -> (i32, Vec<u8>) {
        let path = std::env::temp_dir().join(format!("cg-x64-{}-{name}", std::process::id()));
        std::fs::write(&path, write_exec(text, data, 0).unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let out = Command::new(&path).output().unwrap();
        std::fs::remove_file(&path).unwrap();
        (out.status.code().expect("killed by a signal"), out.stdout)
    }

    fn exit_with(a: &mut Asm, code: Reg) {
        if code != Reg::RDI {
            a.emit(&Inst::Mov {
                w: B64,
                dst: Rm::Reg(Reg::RDI),
                src: code,
            })
            .unwrap();
        }
        a.emit(&Inst::MovImm {
            w: B32,
            dst: Rm::Reg(Reg::RAX),
            imm: 60,
        })
        .unwrap();
        a.emit(&Inst::Syscall).unwrap();
    }

    // One #[test] runs every program in turn: spawning from parallel test
    // threads while another one holds a file open for writing gives ETXTBSY.
    #[test]
    fn native_programs() {
        // exit(42), jumping over a trap.
        let mut a = Asm::new();
        let skip = a.label();
        a.emit(&Inst::MovImm {
            w: B32,
            dst: Rm::Reg(Reg::RDI),
            imm: 42,
        })
        .unwrap();
        a.jmp(skip).unwrap();
        a.emit(&Inst::Ud2).unwrap();
        a.bind(skip).unwrap();
        exit_with(&mut a, Reg::RDI);
        assert_eq!(run("exit42", &a.finish().unwrap(), &[]), (42, vec![]));

        // write(1, "hi", 2); exit(0)
        let mut a = Asm::new();
        a.emit(&Inst::MovImm {
            w: B32,
            dst: Rm::Reg(Reg::RAX),
            imm: 1,
        })
        .unwrap();
        a.emit(&Inst::MovImm {
            w: B32,
            dst: Rm::Reg(Reg::RDI),
            imm: 1,
        })
        .unwrap();
        a.emit(&Inst::MovImm {
            w: B64,
            dst: Rm::Reg(Reg::RSI),
            imm: DATA_VADDR as i32,
        })
        .unwrap();
        a.emit(&Inst::MovImm {
            w: B32,
            dst: Rm::Reg(Reg::RDX),
            imm: 2,
        })
        .unwrap();
        a.emit(&Inst::Syscall).unwrap();
        a.emit(&Inst::Alu {
            op: AluOp::Xor,
            w: B32,
            dst: Rm::Reg(Reg::RDI),
            src: Reg::RDI,
        })
        .unwrap();
        exit_with(&mut a, Reg::RDI);
        assert_eq!(run("hi", &a.finish().unwrap(), b"hi"), (0, b"hi".to_vec()));

        // A loop, a call, R12/R13/RSP addressing, idiv, lock xadd, SSE and
        // setcc. Each step is commented with its running value; exits 42.
        let mut a = Asm::new();
        let (f, top) = (a.label(), a.label());
        let e = |a: &mut Asm, i: Inst| a.emit(&i).unwrap();
        let rsp = |d| Mem::at(Reg::RSP, d);
        e(
            &mut a,
            Inst::AluImm {
                op: AluOp::Sub,
                w: B64,
                dst: Rm::Reg(Reg::RSP),
                imm: 32,
            },
        );
        e(
            &mut a,
            Inst::Mov {
                w: B64,
                dst: Rm::Reg(Reg::R12),
                src: Reg::RSP,
            },
        );
        e(
            &mut a,
            Inst::Mov {
                w: B64,
                dst: Rm::Reg(Reg::R13),
                src: Reg::RSP,
            },
        );
        e(
            &mut a,
            Inst::MovImm {
                w: B64,
                dst: Rm::Mem(Mem::at(Reg::R12, 0)),
                imm: 100,
            },
        );
        e(
            &mut a,
            Inst::Load {
                w: B64,
                dst: Reg::RAX,
                src: Mem::at(Reg::R13, 0),
            },
        ); // 100
        e(
            &mut a,
            Inst::MovImm {
                w: B32,
                dst: Rm::Reg(Reg::RCX),
                imm: 7,
            },
        );
        e(&mut a, Inst::Cqo);
        e(
            &mut a,
            Inst::Unary {
                op: UnOp::Idiv,
                w: B64,
                dst: Rm::Reg(Reg::RCX),
            },
        ); // rax 14, rdx 2
        e(
            &mut a,
            Inst::Imul {
                w: B64,
                dst: Reg::RAX,
                src: Rm::Reg(Reg::RDX),
            },
        ); // 28
        e(
            &mut a,
            Inst::MovImm {
                w: B64,
                dst: Rm::Mem(rsp(8)),
                imm: 10,
            },
        );
        e(
            &mut a,
            Inst::Mov {
                w: B64,
                dst: Rm::Reg(Reg::RBX),
                src: Reg::RAX,
            },
        );
        e(
            &mut a,
            Inst::LockXadd {
                w: B64,
                dst: rsp(8),
                src: Reg::RBX,
            },
        ); // [rsp+8] 38
        e(
            &mut a,
            Inst::AluLoad {
                op: AluOp::Add,
                w: B64,
                dst: Reg::RAX,
                src: rsp(8),
            },
        ); // 66
        let (x0, x1) = (Xmm::new(0).unwrap(), Xmm::new(9).unwrap());
        e(
            &mut a,
            Inst::Cvtsi2s {
                fp: Fp::F64,
                w: B64,
                dst: x0,
                src: Rm::Reg(Reg::RAX),
            },
        );
        e(
            &mut a,
            Inst::MovImm {
                w: B32,
                dst: Rm::Reg(Reg::R8),
                imm: 2,
            },
        );
        e(
            &mut a,
            Inst::Cvtsi2s {
                fp: Fp::F64,
                w: B32,
                dst: x1,
                src: Rm::Reg(Reg::R8),
            },
        );
        e(
            &mut a,
            Inst::SseArith {
                op: SseOp::Div,
                fp: Fp::F64,
                dst: x0,
                src: XRm::Xmm(x1),
            },
        );
        e(
            &mut a,
            Inst::Cvtts2si {
                fp: Fp::F64,
                w: B64,
                dst: Reg::RAX,
                src: XRm::Xmm(x0),
            },
        ); // 33
        e(
            &mut a,
            Inst::AluImm {
                op: AluOp::Cmp,
                w: B64,
                dst: Rm::Reg(Reg::RAX),
                imm: 33,
            },
        );
        e(
            &mut a,
            Inst::Setcc {
                cc: Cc::E,
                dst: Rm::Reg(Reg::RSI),
            },
        );
        e(
            &mut a,
            Inst::Movzx {
                w: B32,
                dst: Reg::RSI,
                src_w: B8,
                src: Rm::Reg(Reg::RSI),
            },
        ); // 1
        e(
            &mut a,
            Inst::Alu {
                op: AluOp::Add,
                w: B32,
                dst: Rm::Reg(Reg::RAX),
                src: Reg::RSI,
            },
        ); // 34
        // Count RCX from 4 down to 0, adding 1 each time.
        e(
            &mut a,
            Inst::MovImm {
                w: B32,
                dst: Rm::Reg(Reg::RCX),
                imm: 4,
            },
        );
        a.bind(top).unwrap();
        e(
            &mut a,
            Inst::AluImm {
                op: AluOp::Add,
                w: B64,
                dst: Rm::Reg(Reg::RAX),
                imm: 1,
            },
        );
        e(
            &mut a,
            Inst::AluImm {
                op: AluOp::Sub,
                w: B64,
                dst: Rm::Reg(Reg::RCX),
                imm: 1,
            },
        );
        a.jcc(Cc::Ne, top).unwrap(); // 38
        e(&mut a, Inst::Push(Reg::RAX));
        a.call(f).unwrap(); // rax 4
        e(&mut a, Inst::Pop(Reg::RDI));
        e(
            &mut a,
            Inst::Alu {
                op: AluOp::Add,
                w: B64,
                dst: Rm::Reg(Reg::RDI),
                src: Reg::RAX,
            },
        ); // 42
        exit_with(&mut a, Reg::RDI);
        a.bind(f).unwrap();
        e(
            &mut a,
            Inst::MovImm {
                w: B32,
                dst: Rm::Reg(Reg::RAX),
                imm: 4,
            },
        );
        e(&mut a, Inst::Ret);
        assert_eq!(run("mix", &a.finish().unwrap(), &[]), (42, vec![]));

        // ud2 traps: the process dies by SIGILL, not with an exit code.
        let mut a = Asm::new();
        a.emit(&Inst::Ud2).unwrap();
        let path = std::env::temp_dir().join(format!("cg-x64-{}-trap", std::process::id()));
        std::fs::write(&path, write_exec(&a.finish().unwrap(), &[], 0).unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let status = Command::new(&path).status().unwrap();
        std::fs::remove_file(&path).unwrap();
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(status.signal(), Some(4)); // SIGILL
    }
}
