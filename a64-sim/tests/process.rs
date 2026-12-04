//! Process-level tests: hand-built ELF files, the Linux initial stack, the
//! syscalls, and the `a64-sim` binary.

mod common;
use a64_sim::mem::{PAGE, PROT_READ, PROT_WRITE};
use a64_sim::{Config, Machine, STACK_TOP, Signal, Stop};
use common::*;

/// A static ELF64 AArch64 executable: one PT_LOAD per (vaddr, flags,
/// bytes, memsz) segment, the code segment's file offset congruent to its
/// address mod the page size. The ELF and program headers sit in the first
/// page, which the first segment maps when its vaddr is page-aligned and
/// it starts at file offset 0.
fn elf(entry: u64, segs: &[(u64, u32, Vec<u8>, u64)]) -> Vec<u8> {
    let phnum = segs.len();
    let mut file = vec![0u8; PAGE as usize];
    let mut ph = Vec::new();
    for (i, (vaddr, flags, bytes, memsz)) in segs.iter().enumerate() {
        // Segment 0 starts at offset 0 (it includes the headers), the rest
        // at a page-aligned offset with the same in-page offset as vaddr.
        let off = if i == 0 {
            0
        } else {
            let base = file.len().div_ceil(PAGE as usize) * PAGE as usize;
            base + (vaddr % PAGE) as usize
        };
        let (data_off, filesz) = if i == 0 {
            // bytes go right after the header page
            (PAGE as usize, PAGE + bytes.len() as u64)
        } else {
            (off, bytes.len() as u64)
        };
        if file.len() < data_off + bytes.len() {
            file.resize(data_off + bytes.len(), 0);
        }
        file[data_off..data_off + bytes.len()].copy_from_slice(bytes);
        let (p_vaddr, p_memsz) = if i == 0 {
            (*vaddr - PAGE, *memsz + PAGE)
        } else {
            (*vaddr, *memsz)
        };
        ph.extend(1u32.to_le_bytes()); // PT_LOAD
        ph.extend(flags.to_le_bytes());
        ph.extend((off as u64).to_le_bytes());
        ph.extend(p_vaddr.to_le_bytes());
        ph.extend(p_vaddr.to_le_bytes());
        ph.extend(filesz.to_le_bytes());
        ph.extend(p_memsz.to_le_bytes());
        ph.extend(PAGE.to_le_bytes());
    }
    let mut h = Vec::new();
    h.extend(b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0");
    h.extend(2u16.to_le_bytes()); // ET_EXEC
    h.extend(183u16.to_le_bytes()); // EM_AARCH64
    h.extend(1u32.to_le_bytes());
    h.extend(entry.to_le_bytes());
    h.extend(64u64.to_le_bytes()); // e_phoff
    h.extend(0u64.to_le_bytes()); // e_shoff
    h.extend(0u32.to_le_bytes()); // e_flags
    h.extend(64u16.to_le_bytes()); // e_ehsize
    h.extend(56u16.to_le_bytes()); // e_phentsize
    h.extend((phnum as u16).to_le_bytes());
    h.extend([0u8; 6]); // shentsize, shnum, shstrndx
    assert_eq!(h.len(), 64);
    file[..64].copy_from_slice(&h);
    file[64..64 + ph.len()].copy_from_slice(&ph);
    file
}

fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|w| w.to_le_bytes()).collect()
}

const TEXT: u64 = 0x40_1000;
const PF_RX: u32 = 5;
const PF_RW: u32 = 6;

/// write(1, "hi", 2); exit(7) with the message after the code.
fn hi_elf() -> Vec<u8> {
    let mut code = words(&[
        movz(T, 0, 1, 0),  // mov x0, #1
        adr(F, 1, 7 * 4),  // adr x1, msg (8 instructions from code start)
        movz(T, 2, 2, 0),  // mov x2, #2
        movz(T, 8, 64, 0), // mov x8, #64 (write)
        SVC0,
        movz(T, 0, 7, 0),  // mov x0, #7
        movz(T, 8, 93, 0), // mov x8, #93 (exit)
        SVC0,
    ]);
    code.extend(b"hi");
    let len = code.len() as u64;
    elf(TEXT, &[(TEXT, PF_RX, code, len)])
}

const T: bool = true;
const F: bool = false;

fn spawn(image: &[u8], argv: &[&[u8]]) -> Machine {
    Machine::spawn(Config::default(), image, argv, &[b"A=1"]).unwrap()
}

#[test]
fn hello_elf_writes_hi_and_exits_7() {
    let mut m = spawn(&hi_elf(), &[b"hi"]);
    assert_eq!(m.pc, TEXT);
    assert_eq!(m.run(100), Stop::Exit(7));
    assert_eq!(m.stdout, b"hi");
    assert_eq!((m.x[0], m.x[8]), (7, 93));
    assert_eq!(m.steps, 7, "exit does not retire");
}

#[test]
fn binary_runs_the_elf() {
    let dir = std::env::temp_dir().join(format!("a64-sim-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("hi.elf");
    std::fs::write(&path, hi_elf()).unwrap();
    let bin = env!("CARGO_BIN_EXE_a64-sim");
    let out = std::process::Command::new(bin)
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.stdout, b"hi");
    assert_eq!(out.status.code(), Some(7));
    // an unsupported instruction: status 125 and a message naming it
    let bad = elf(TEXT, &[(TEXT, PF_RX, words(&[0x0E20_8400]), 4)]); // add v0.8b, v0.8b, v0.8b
    std::fs::write(&path, bad).unwrap();
    let out = std::process::Command::new(bin)
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(125));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("0x0e208400") && err.contains("0x401000"),
        "{err}"
    );
    // udf: 128 + SIGILL
    std::fs::write(&path, elf(TEXT, &[(TEXT, PF_RX, words(&[0]), 4)])).unwrap();
    let out = std::process::Command::new(bin)
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(128 + 4));
    // step limit, bad usage, missing file
    std::fs::write(&path, elf(TEXT, &[(TEXT, PF_RX, words(&[b_imm(F, 0)]), 4)])).unwrap();
    let out = std::process::Command::new(bin)
        .args(["run", "--max-steps", "1000"])
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(125));
    let out = std::process::Command::new(bin)
        .arg("help")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let out = std::process::Command::new(bin)
        .args(["run", "/nonexistent/x.elf"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn elf_segments_and_permissions() {
    // A read-only data segment and a read/write .bss-like segment.
    const RO: u64 = 0x50_0000;
    const RW: u64 = 0x60_0008;
    let code = words(&[
        movz(T, 1, 0x50, 1),      // x1 = RO
        ldst_uimm(3, 1, 2, 1, 0), // ldr x2, [x1]
        movz(T, 3, 0x60, 1),      // x3 = 0x60_0000
        ldst_uimm(3, 1, 4, 3, 1), // ldr x4, [x3, #8]: initialized data
        ldst_uimm(3, 1, 5, 3, 3), // ldr x5, [x3, #24]: past filesz, zero
        ldst_uimm(3, 0, 2, 3, 2), // str x2, [x3, #16]
        ldst_uimm(3, 0, 2, 1, 0), // str x2, [x1]: read-only, SIGSEGV
    ]);
    let n = code.len() as u64;
    let image = elf(
        TEXT,
        &[
            (TEXT, PF_RX, code, n),
            (RO, 4, 0x1122_3344_5566_7788u64.to_le_bytes().to_vec(), 8),
            (RW, PF_RW, 0xAAu64.to_le_bytes().to_vec(), 0x2000),
        ],
    );
    let mut m = spawn(&image, &[b"p"]);
    let stop = m.run(100);
    assert_eq!(
        stop,
        Stop::Signal {
            sig: Signal::Segv,
            pc: TEXT + 24,
            addr: RO
        }
    );
    assert_eq!((m.x[2], m.x[4], m.x[5]), (0x1122_3344_5566_7788, 0xAA, 0));
    assert_eq!(peek(&m, RW + 8, 8), 0x1122_3344_5566_7788);
    // memsz past filesz is mapped and zero
    assert_eq!(m.mem.prot(RW + 0x2000 - 1), Some(PROT_READ | PROT_WRITE));
}

#[test]
fn elf_rejections() {
    let good = hi_elf();
    let mut m = Machine::new(Config::default());
    assert!(
        m.load_elf(b"not an elf at all, really not one; it is long enough to parse .....")
            .unwrap_err()
            .contains("not an ELF")
    );
    let mut bad = good.clone();
    bad[18] = 62; // EM_X86_64
    assert!(m.load_elf(&bad).unwrap_err().contains("EM_AARCH64"));
    let mut bad = good.clone();
    bad[16] = 3; // ET_DYN
    assert!(m.load_elf(&bad).unwrap_err().contains("ET_EXEC"));
    let mut bad = good.clone();
    bad[4] = 1; // ELFCLASS32
    assert!(m.load_elf(&bad).unwrap_err().contains("ELF64"));
    let mut bad = good.clone();
    bad[64..68].copy_from_slice(&3u32.to_le_bytes()); // PT_INTERP
    assert!(m.load_elf(&bad).unwrap_err().contains("PT_INTERP"));
    let mut bad = good;
    bad[64 + 32..64 + 40].copy_from_slice(&u64::MAX.to_le_bytes()); // filesz
    assert!(m.load_elf(&bad).unwrap_err().contains("bad sizes"));
}

#[test]
fn initial_stack_layout() {
    let m = spawn(&hi_elf(), &[b"prog", b"arg1"]);
    let sp = m.sp;
    assert_eq!(sp % 16, 0);
    assert!(sp < STACK_TOP);
    let word = |i: u64| peek(&m, sp + 8 * i, 8);
    let cstr = |mut a: u64| {
        let mut s = Vec::new();
        loop {
            let b = peek(&m, a, 1) as u8;
            if b == 0 {
                return s;
            }
            s.push(b);
            a += 1;
        }
    };
    assert_eq!(word(0), 2);
    assert_eq!(cstr(word(1)), b"prog");
    assert_eq!(cstr(word(2)), b"arg1");
    assert_eq!(word(3), 0);
    assert_eq!(cstr(word(4)), b"A=1");
    assert_eq!(word(5), 0);
    let mut aux = std::collections::HashMap::new();
    let mut i = 6;
    while word(i) != 0 {
        aux.insert(word(i), word(i + 1));
        i += 2;
    }
    assert_eq!(aux[&6], PAGE); // AT_PAGESZ
    assert_eq!(aux[&9], TEXT); // AT_ENTRY
    assert_eq!(aux[&3], TEXT - PAGE + 64); // AT_PHDR
    assert_eq!(aux[&5], 1); // AT_PHNUM
    assert!(aux[&25] > sp && aux[&25] + 16 <= STACK_TOP); // AT_RANDOM
}

/// Runs `code` (then BRK) as a raw image with a stack; returns the machine.
fn sys(code: &[u32], regs: &[(usize, u64)]) -> Machine {
    let mut m = machine(code);
    m.setup_stack(&[b"t"], &[], None).unwrap();
    for &(r, v) in regs {
        m.x[r] = v;
    }
    let stop = m.run(1000);
    assert!(matches!(stop, Stop::Breakpoint { imm: 0, .. }), "{stop}");
    m
}

const fn neg(e: u64) -> u64 {
    e.wrapping_neg()
}

#[test]
fn syscalls_io() {
    // write(2, buf, 3), write(5, ...) = -EBADF, write(1, unmapped) = -EFAULT,
    // writev(1, iov, 2), read(0, buf, 8) from stdin, close(0), close(9)
    let mut m = machine(&[
        movz(T, 8, 64, 0),
        movz(T, 0, 2, 0),
        SVC0,
        add_imm(T, F, F, 20, 0, 0, F),
        movz(T, 0, 5, 0),
        SVC0,
        add_imm(T, F, F, 21, 0, 0, F),
        movz(T, 0, 1, 0),
        movz(T, 1, 0x7, 2),
        SVC0,
        add_imm(T, F, F, 22, 0, 0, F),
        movz(T, 8, 66, 0), // writev(1, x9, 2)
        movz(T, 0, 1, 0),
        add_imm(T, F, F, 1, 9, 0, F),
        movz(T, 2, 2, 0),
        SVC0,
        add_imm(T, F, F, 23, 0, 0, F),
        movz(T, 8, 63, 0), // read(0, x10, 8)
        movz(T, 0, 0, 0),
        add_imm(T, F, F, 1, 10, 0, F),
        movz(T, 2, 8, 0),
        SVC0,
        add_imm(T, F, F, 24, 0, 0, F),
        movz(T, 8, 57, 0), // close(0), close(9)
        movz(T, 0, 0, 0),
        SVC0,
        add_imm(T, F, F, 25, 0, 0, F),
        movz(T, 0, 9, 0),
        SVC0,
    ]);
    let buf = DATA + 0x100;
    poke(&mut m, buf, b"err");
    let iov = DATA + 0x200;
    poke(&mut m, iov, &(buf).to_le_bytes());
    poke(&mut m, iov + 8, &2u64.to_le_bytes());
    poke(&mut m, iov + 16, &(buf + 1).to_le_bytes());
    poke(&mut m, iov + 24, &2u64.to_le_bytes());
    m.x[1] = buf;
    m.x[2] = 3;
    m.x[9] = iov;
    m.x[10] = DATA + 0x300;
    m.stdin = b"input".to_vec();
    assert!(matches!(m.run(1000), Stop::Breakpoint { imm: 0, .. }));
    assert_eq!(m.stderr, b"err");
    assert_eq!(m.stdout, b"errr");
    assert_eq!(
        (m.x[20], m.x[21], m.x[22], m.x[23], m.x[24], m.x[25], m.x[0]),
        (3, neg(9), neg(14), 4, 5, 0, neg(9))
    );
    assert_eq!(
        peek(&m, DATA + 0x300, 5),
        u64::from_le_bytes(*b"input\0\0\0")
    );
}

#[test]
fn syscalls_memory() {
    let m = sys(
        &[
            // brk(0) -> x20; brk(x20 + 0x2001) -> x21; store at the new top
            movz(T, 8, 214, 0),
            movz(T, 0, 0, 0),
            SVC0,
            add_imm(T, F, F, 20, 0, 0, F),
            add_imm(T, F, F, 0, 0, 2, T),
            add_imm(T, F, F, 0, 0, 1, F),
            SVC0,
            add_imm(T, F, F, 21, 0, 0, F),
            ldst_imm9(0, 0, 0, 0, -1, 0), // strb w0, [x0, #-1]
            // mmap(0, 0x3000, RW, PRIVATE|ANON, -1, 0) -> x22; store into it
            movz(T, 8, 222, 0),
            movz(T, 0, 0, 0),
            movz(T, 1, 0x3000, 0),
            movz(T, 2, 3, 0),
            movz(T, 3, 0x22, 0),
            movn(T, 4, 0, 0),
            movz(T, 5, 0, 0),
            SVC0,
            add_imm(T, F, F, 22, 0, 0, F),
            ldst_uimm(3, 0, 22, 22, 0),
            // mprotect(x22, 0x1000, PROT_READ) -> x23
            movz(T, 8, 226, 0),
            movz(T, 1, 0x1000, 0),
            movz(T, 2, 1, 0),
            SVC0,
            add_imm(T, F, F, 23, 0, 0, F),
            // munmap(x22 + 0x1000, 0x2000) -> x24; munmap(x22 + 1, ...) -> x25
            movz(T, 8, 215, 0),
            add_imm(T, F, F, 0, 22, 1, T),
            movz(T, 1, 0x2000, 0),
            SVC0,
            add_imm(T, F, F, 24, 0, 0, F),
            add_imm(T, F, F, 0, 22, 1, F),
            SVC0,
            add_imm(T, F, F, 25, 0, 0, F),
            // mmap(MAP_FIXED at DATA + 0x8000, 0x1000) -> x26
            movz(T, 8, 222, 0),
            movz(T, 0, 0x4, 1),
            add_imm(T, F, F, 0, 0, 8, T),
            movz(T, 1, 0x1000, 0),
            movz(T, 2, 3, 0),
            movz(T, 3, 0x32, 0),
            SVC0,
            add_imm(T, F, F, 26, 0, 0, F),
            // mmap(len 0) -> x27
            movz(T, 1, 0, 0),
            movz(T, 3, 0x22, 0),
            SVC0,
            add_imm(T, F, F, 27, 0, 0, F),
        ],
        &[],
    );
    let brk0 = m.x[20];
    assert_eq!(brk0 % PAGE, 0);
    assert_eq!(m.x[21], brk0 + 0x2001);
    assert_eq!(peek(&m, brk0 + 0x2000, 1), 0x01);
    let map = m.x[22];
    assert_eq!(map % PAGE, 0);
    assert_eq!(peek(&m, map, 8), map);
    assert_eq!(m.mem.prot(map), Some(PROT_READ));
    assert_eq!((m.x[23], m.x[24], m.x[25]), (0, 0, neg(22)));
    assert_eq!(
        (m.mem.prot(map + 0x1000), m.mem.prot(map + 0x2000)),
        (None, None)
    );
    assert_eq!(m.x[26], DATA + 0x8000);
    assert_eq!(
        peek(&m, DATA + 0x8000, 8),
        0,
        "MAP_FIXED replaced the page with zeros"
    );
    assert_eq!(m.x[27], neg(22));
}

#[test]
fn brk_shrinks_and_refuses_below_start() {
    let m = sys(
        &[
            movz(T, 8, 214, 0),
            movz(T, 0, 0, 0),
            SVC0,
            add_imm(T, F, F, 20, 0, 0, F),
            add_imm(T, F, F, 0, 0, 4, T), // grow by 4 pages
            SVC0,
            add_imm(T, F, F, 0, 20, 1, F), // shrink to start + 1
            SVC0,
            add_imm(T, F, F, 21, 0, 0, F),
            add_imm(T, T, F, 0, 20, 1, T), // below the start: unchanged
            SVC0,
            add_imm(T, F, F, 22, 0, 0, F),
        ],
        &[],
    );
    let start = m.x[20];
    assert_eq!((m.x[21], m.x[22]), (start + 1, start + 1));
    assert_eq!(m.mem.prot(start), Some(PROT_READ | PROT_WRITE));
    assert_eq!(m.mem.prot(start + PAGE), None);
}

#[test]
fn syscalls_misc() {
    let m = sys(
        &[
            // clock_gettime(CLOCK_MONOTONIC, x9) and (CLOCK_REALTIME, x9 + 16)
            movz(T, 8, 113, 0),
            movz(T, 0, 1, 0),
            add_imm(T, F, F, 1, 9, 0, F),
            SVC0,
            add_imm(T, F, F, 20, 0, 0, F),
            movz(T, 0, 0, 0),
            add_imm(T, F, F, 1, 9, 16, F),
            SVC0,
            // getrandom(x9 + 32, 16, 0) -> x21
            movz(T, 8, 278, 0),
            add_imm(T, F, F, 0, 9, 32, F),
            movz(T, 1, 16, 0),
            movz(T, 2, 0, 0),
            SVC0,
            add_imm(T, F, F, 21, 0, 0, F),
            // rt_sigaction(SIGPIPE, x9 + 64, x9 + 64, 8) -> x22
            movz(T, 8, 134, 0),
            movz(T, 0, 13, 0),
            add_imm(T, F, F, 1, 9, 64, F),
            add_imm(T, F, F, 2, 9, 64, F),
            movz(T, 3, 8, 0),
            SVC0,
            add_imm(T, F, F, 22, 0, 0, F),
            // getrlimit(RLIMIT_STACK, x9 + 128) -> x23; setrlimit -> x24
            movz(T, 8, 163, 0),
            movz(T, 0, 3, 0),
            add_imm(T, F, F, 1, 9, 128, F),
            SVC0,
            add_imm(T, F, F, 23, 0, 0, F),
            movz(T, 8, 164, 0),
            movz(T, 0, 3, 0),
            SVC0,
            add_imm(T, F, F, 24, 0, 0, F),
            // prlimit64(0, RLIMIT_NOFILE, 0, x9 + 144) -> x25
            movz(T, 8, 261, 0),
            movz(T, 0, 0, 0),
            movz(T, 1, 7, 0),
            movz(T, 2, 0, 0),
            add_imm(T, F, F, 3, 9, 144, F),
            SVC0,
            add_imm(T, F, F, 25, 0, 0, F),
            // nanosleep, getpid, rt_sigprocmask
            movz(T, 8, 101, 0),
            SVC0,
            add_imm(T, F, F, 26, 0, 0, F),
            movz(T, 8, 172, 0),
            SVC0,
            add_imm(T, F, F, 27, 0, 0, F),
            movz(T, 8, 135, 0),
            movz(T, 2, 0, 0),
            SVC0,
            add_imm(T, F, F, 28, 0, 0, F),
        ],
        &[(9, DATA + 0x100)],
    );
    let b = DATA + 0x100;
    assert_eq!(
        (m.x[20], m.x[21], m.x[22], m.x[23], m.x[24], m.x[25]),
        (0, 16, 0, 0, 0, 0)
    );
    assert!(peek(&m, b + 8, 8) < 1_000_000_000);
    assert!(
        peek(&m, b + 16, 8) > 1_600_000_000,
        "realtime seconds since 1970"
    );
    assert!(peek(&m, b + 32, 8) != 0 || peek(&m, b + 40, 8) != 0);
    assert_eq!(peek(&m, b + 64, 8), 0, "old action: SIG_DFL");
    assert_eq!(peek(&m, b + 128, 8), Config::default().stack_size);
    assert_eq!(peek(&m, b + 144, 8), u64::MAX);
    assert_eq!((m.x[26], m.x[27], m.x[28]), (0, 1, 0));
    // getrandom repeats for one seed
    let m2 = sys(
        &[movz(T, 8, 278, 0), movz(T, 1, 16, 0), SVC0],
        &[(0, b + 32)],
    );
    let m3 = sys(
        &[movz(T, 8, 278, 0), movz(T, 1, 16, 0), SVC0],
        &[(0, b + 32)],
    );
    assert_eq!(peek(&m2, b + 32, 8), peek(&m3, b + 32, 8));
}

#[test]
fn unsupported_syscalls_stop() {
    for (nr, regs) in [
        (220u64, vec![]),
        (113, vec![(0usize, 99u64)]),
        (222, vec![(3, 0x02)]),
        (261, vec![(0, 5)]),
    ] {
        let mut m = machine(&[movz(T, 8, nr as u32, 0), SVC0]);
        m.setup_stack(&[], &[], None).unwrap();
        for (r, v) in regs {
            m.x[r] = v;
        }
        match m.run(10) {
            Stop::Syscall { pc, nr: n, .. } => assert_eq!((pc, n), (CODE + 4, nr)),
            s => panic!("{nr}: {s}"),
        }
    }
    let stop = Stop::Syscall {
        pc: 4,
        nr: 56,
        why: "not implemented",
    };
    assert_eq!(
        stop.to_string(),
        "unsupported syscall 56 (not implemented) at pc 0x4"
    );
}

#[test]
fn exit_group_keeps_low_byte() {
    let (_, stop) = stop_of(&[movz(T, 8, 94, 0), movz(T, 0, 0x1FF, 0), SVC0], &[]);
    assert_eq!(stop, Stop::Exit(0xFF));
}

#[test]
fn raw_image_load() {
    let mut m = Machine::new(Config::default());
    assert!(m.load_raw(0x1001, &[0; 4], 0, PROT_READ).is_err());
    m.load_raw(
        0x2_0000,
        &words(&[movz(T, 0, 42, 0), BRK0]),
        0x10,
        PROT_READ | a64_sim::mem::PROT_EXEC,
    )
    .unwrap();
    assert_eq!(
        m.run(10),
        Stop::Breakpoint {
            pc: 0x2_0004,
            imm: 0
        }
    );
    assert_eq!(m.x[0], 42);
}
