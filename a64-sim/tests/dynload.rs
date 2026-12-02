//! The minimal dynamic loader and the host-call bridge, on a shared library
//! built by hand here (independent of `cg-a64`'s writer, which
//! `cg-a64/tests/elf_so.rs` checks against this loader).

use a64_sim::{CallError, Config, Machine, Stop};

const BASE: u64 = 0x1000_0000;
const HOST: u64 = 0x2000_0000;
const ADD_X0_X0_X1: u32 = 0x8b01_0000;
const RET: u32 = 0xd65f_03c0;
const SLOT: u64 = 0x1090;

fn put(f: &mut [u8], at: usize, b: &[u8]) {
    f[at..at + b.len()].copy_from_slice(b);
}

fn put64(f: &mut [u8], at: usize, words: &[u64]) {
    for (i, w) in words.iter().enumerate() {
        put(f, at + 8 * i, &w.to_le_bytes());
    }
}

/// An `ET_DYN` with `f(a, b) = a + b` at 0x200 (R+X segment at 0), and a
/// R+W segment at 0x1000 holding `.dynamic` and one pointer slot that an
/// `R_AARCH64_RELATIVE` sets to `f`. `rw_flags` are the second segment's
/// `p_flags`; `extra_tag` is appended to `.dynamic`.
fn lib(rw_flags: u32, extra_tag: Option<(u64, u64)>) -> Vec<u8> {
    let mut f = vec![0u8; 0x1100];
    let mut h = Vec::new();
    h.extend(b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0");
    h.extend(3u16.to_le_bytes()); // ET_DYN
    h.extend(183u16.to_le_bytes());
    h.extend(1u32.to_le_bytes());
    h.extend(0u64.to_le_bytes());
    h.extend(64u64.to_le_bytes());
    h.extend(0u64.to_le_bytes());
    h.extend(0u32.to_le_bytes());
    for v in [64u16, 56, 3, 64, 0, 0] {
        h.extend(v.to_le_bytes());
    }
    put(&mut f, 0, &h);
    // (type, flags, offset/vaddr, size)
    for (i, (ty, flags, at, size)) in [
        (1u32, 5u32, 0u64, 0x208u64),
        (1, rw_flags, 0x1000, 0x100),
        (2, 6, 0x1000, 0x90),
    ]
    .into_iter()
    .enumerate()
    {
        let p = 64 + 56 * i;
        put(&mut f, p, &ty.to_le_bytes());
        put(&mut f, p + 4, &flags.to_le_bytes());
        put64(&mut f, p + 8, &[at, at, at, size, size, 0x1000]);
    }
    // .dynsym: null, then f (GLOBAL FUNC, defined).
    put(&mut f, 0x118, &1u32.to_le_bytes());
    f[0x11c] = 0x12;
    put(&mut f, 0x11e, &1u16.to_le_bytes());
    put64(&mut f, 0x120, &[0x200, 8]);
    put(&mut f, 0x130, b"\0f\0");
    // DT_HASH: nbucket 1, nchain 2, bucket [1], chain [0, 0].
    for (i, w) in [1u32, 2, 1, 0, 0].iter().enumerate() {
        put(&mut f, 0x138 + 4 * i, &w.to_le_bytes());
    }
    put64(&mut f, 0x150, &[SLOT, 1027, 0x200]); // R_AARCH64_RELATIVE
    put(&mut f, 0x200, &ADD_X0_X0_X1.to_le_bytes());
    put(&mut f, 0x204, &RET.to_le_bytes());
    let mut tags = vec![
        (4, 0x138),
        (5, 0x130),
        (6, 0x100),
        (10, 3),
        (11, 24),
        (7, 0x150),
        (8, 24),
        (9, 24),
    ];
    tags.extend(extra_tag);
    for (k, (t, v)) in tags.into_iter().enumerate() {
        put64(&mut f, 0x1000 + 16 * k, &[t, v]);
    }
    f
}

fn machine() -> Machine {
    let mut m = Machine::new(Config::default());
    m.setup_stack(&[b"host"], &[], None).unwrap();
    m
}

#[test]
fn loads_relocates_and_calls() {
    let mut m = machine();
    let fns = m.map_host_fns(HOST, 0).unwrap();
    let lib = m.load_so(&lib(6, None), BASE, 4096, &mut |_| None).unwrap();
    let f = lib.export("f").unwrap();
    assert_eq!(f, BASE + 0x200);
    assert_eq!(lib.reloc_counts, (1, 0, 0, 0));
    let mut slot = [0u8; 8];
    m.mem
        .read(BASE + SLOT, &mut slot, a64_sim::mem::PROT_READ)
        .unwrap();
    assert_eq!(u64::from_le_bytes(slot), f);
    let mut no_host = |_: &mut Machine, _| Err("none".to_string());
    assert_eq!(m.call(&fns, f, &[2, 3], 10, &mut no_host), Ok(5));
    // The caller's pc and lr are restored after the call.
    assert_eq!((m.pc, m.x[30]), (0, 0));
}

#[test]
fn refuses_text_relocations_and_startup_work() {
    let mut m = machine();
    let e = m
        .load_so(&lib(4, None), BASE, 4096, &mut |_| None)
        .unwrap_err();
    assert!(e.contains("text relocation"), "{e}");
    for (tag, name) in [(12, "DT_INIT"), (25, "DT_INIT_ARRAY"), (22, "DT_TEXTREL")] {
        let mut m = machine();
        let e = m
            .load_so(&lib(6, Some((tag, 0x200))), BASE, 4096, &mut |_| None)
            .unwrap_err();
        assert!(e.contains(name), "{e}");
    }
    // A relocation outside the library's own segments (here into the
    // host stack's address range) is refused, not written.
    let mut bad = lib(6, None);
    bad[0x150..0x158].copy_from_slice(&0x7000_0000u64.to_le_bytes());
    let mut m = machine();
    let e = m.load_so(&bad, BASE, 4096, &mut |_| None).unwrap_err();
    assert!(e.contains("outside the library's segments"), "{e}");
    // p_align 4 KiB is too small for a 16 KiB-page kernel.
    let mut m = machine();
    let e = m
        .load_so(&lib(6, None), BASE, 16384, &mut |_| None)
        .unwrap_err();
    assert!(e.contains("p_align"), "{e}");
}

#[test]
fn host_functions_and_step_limit() {
    // g(x) = host0(x) + 1, calling the host through a pointer in X1.
    // stp x29, x30, [sp, #-16]!; blr x1; add x0, x0, #1;
    // ldp x29, x30, [sp], #16; ret
    let code = [0xa9bf_7bfd, 0xd63f_0020, 0x9100_0400, 0xa8c1_7bfd, RET];
    let mut m = machine();
    let fns = m.map_host_fns(HOST, 1).unwrap();
    assert!(m.mem.map(
        0x3000_0000,
        4096,
        a64_sim::mem::PROT_READ | a64_sim::mem::PROT_EXEC
    ));
    let bytes: Vec<u8> = code.iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
    m.mem.write(0x3000_0000, &bytes, true).unwrap();
    let calls = std::cell::Cell::new(0);
    let mut host = |m: &mut Machine, i: usize| {
        assert_eq!(i, 0);
        calls.set(calls.get() + 1);
        m.x[0] *= 10;
        Ok(())
    };
    let r = m.call(&fns, 0x3000_0000, &[4, fns.addr(0)], 100, &mut host);
    assert_eq!(r, Ok(41));
    assert_eq!(calls.get(), 1);
    // With no steps allowed, the call stops at the limit.
    let r = m.call(&fns, 0x3000_0000 + 16, &[], 0, &mut host);
    assert_eq!(r, Err(CallError::Stop(Stop::StepLimit)));
}
