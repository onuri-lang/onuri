//! Stage-2 build task `linker` (ADR-0010 decision 5): assembles several object files given in
//! one input (sections with alignment, local and global symbols, instructions and data words
//! that refer to symbols), then links them: places the sections, resolves every reference,
//! applies absolute and PC-relative relocations, checks field overflow, and outputs the image
//! and a map of the global symbols. The references are packages of at least 4 files
//! (`pilot/reference/linker/`).
//!
//! This is the grader's model: short on purpose (lists and linear searches), so that it is easy
//! to check against the text.

use crate::bench::Task;
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "linker",
    text: include_str!("../../../pilot/tasks/linker.md"),
    cases,
    expected,
    trace: None,
    no_heap: false,
    contract: None,
};

/// The most input words a case has (the text's limit).
pub const MAX_INPUT: usize = 200;
/// The most words the image may have (error 8 above it).
const MAX_IMAGE: u32 = 160;
const NOP: u32 = 0x7000_0000;

/// One word of a text or data section, before linking.
#[derive(Clone, Copy)]
enum Item {
    Lit(u32),
    /// `A(s) + k`.
    Abs(u32, u32),
    /// `A(s) - A(t)`.
    Diff(u32, u32),
    /// A BR word: offset `A(s) - (P + 1)`, 8 bits, checked.
    Br(u32),
    /// An LDA word: register, symbol, addend; `A(s) + k` in 16 bits, checked.
    Lda(u32, u32, u32),
    /// The second word of LEA: `A(s) - (Q + 1)` where `Q` is this word's address.
    PcEnd(u32),
}

impl Item {
    fn syms(&self) -> Vec<u32> {
        match *self {
            Item::Lit(_) => vec![],
            Item::Abs(s, _) | Item::Br(s) | Item::Lda(_, s, _) | Item::PcEnd(s) => vec![s],
            Item::Diff(s, t) => vec![s, t],
        }
    }
}

#[derive(Clone)]
struct Sec {
    words: Vec<Item>,
    size: u32,
    align: u32,
}

#[derive(Clone)]
struct Obj {
    sec: [Sec; 3],
    /// (symbol, global, section, offset), in order of definition.
    defs: Vec<(u32, bool, usize, u32)>,
}

fn new_obj() -> Obj {
    let s = Sec {
        words: vec![],
        size: 0,
        align: 1,
    };
    Obj {
        sec: [s.clone(), s.clone(), s],
        defs: vec![],
    }
}

/// Operand words after each directive code (index = code), `None` if unknown.
fn arity(op: u32) -> Option<usize> {
    [
        None,
        Some(0),
        Some(1),
        Some(1),
        Some(1),
        Some(1),
        Some(1),
        Some(1),
        Some(2),
        Some(2),
        Some(0),
        Some(1),
        Some(1),
        Some(3),
        Some(2),
    ]
    .get(op as usize)
    .copied()
    .flatten()
}

/// The first pass: the base and the objects, or the first syntax error (code, word index).
fn parse(input: &[u32]) -> Result<(u32, Vec<Obj>), (u32, u32)> {
    let base = *input.first().ok_or((2, 0))?;
    if base > 0xFFFF {
        return Err((3, 0));
    }
    let (mut objs, mut cur, mut pos) = (Vec::<Obj>::new(), 0usize, 1usize);
    while pos < input.len() {
        let at = pos as u32;
        let op = input[pos];
        let n = arity(op).ok_or((1, at))?;
        if pos + 1 + n > input.len() {
            return Err((2, at));
        }
        let a = &input[pos + 1..pos + 1 + n];
        pos += 1 + n;
        if op == 1 {
            objs.push(new_obj());
            cur = 0;
            continue;
        }
        let o = objs.last_mut().ok_or((4, at))?;
        let bad = match op {
            2 => a[0] > 2,
            3 => a[0] > 4,
            4 | 5 | 8 | 11 | 12 => a[0] > 31,
            7 => a[0] == 0 || a[0] > 64,
            9 => a[0] > 31 || a[1] > 31,
            13 | 14 => a[0] > 15 || a[1] > 31,
            _ => false,
        };
        if bad {
            return Err((3, at));
        }
        if (op >= 10 && cur != 0) || (matches!(op, 6 | 8 | 9) && cur == 2) {
            return Err((5, at));
        }
        let fill = if cur == 0 { NOP } else { 0 };
        let mut emit: Vec<Item> = vec![];
        match op {
            2 => cur = a[0] as usize,
            3 => {
                let al = 1 << a[0];
                let s = &mut o.sec[cur];
                s.align = s.align.max(al);
                let pad = s.size.next_multiple_of(al) - s.size;
                emit = vec![Item::Lit(fill); pad as usize];
            }
            4 | 5 => o.defs.push((a[0], op == 5, cur, o.sec[cur].size)),
            6 => emit = vec![Item::Lit(a[0])],
            7 => emit = vec![Item::Lit(0); a[0] as usize],
            8 => emit = vec![Item::Abs(a[0], a[1])],
            9 => emit = vec![Item::Diff(a[0], a[1])],
            10 => emit = vec![Item::Lit(NOP)],
            11 => emit = vec![Item::Br(a[0])],
            12 => emit = vec![Item::Lit(0x2000_0000), Item::Abs(a[0], 0)],
            13 => emit = vec![Item::Lda(a[0], a[1], a[2])],
            _ => emit = vec![Item::Lit(0x4000_0000 | a[0] << 16), Item::PcEnd(a[1])],
        }
        let s = &mut o.sec[cur];
        s.size += emit.len() as u32;
        if cur != 2 {
            s.words.extend(emit);
        }
    }
    Ok((base, objs))
}

/// The definition a reference to `s` from object `o` uses: (object, section, offset).
fn lookup(objs: &[Obj], o: usize, s: u32) -> Option<(usize, usize, u32)> {
    if let Some(d) = objs[o].defs.iter().find(|d| d.0 == s) {
        return Some((o, d.2, d.3));
    }
    objs.iter().enumerate().find_map(|(i, ob)| {
        ob.defs
            .iter()
            .find(|d| d.0 == s && d.1)
            .map(|d| (i, d.2, d.3))
    })
}

fn fail(errs: &[(u32, u32)]) -> Vec<u32> {
    let mut out = vec![errs.len() as u32];
    out.extend(errs.iter().flat_map(|e| [e.0, e.1]));
    out
}

pub fn expected(input: &[u32]) -> Vec<u32> {
    let (base, objs) = match parse(input) {
        Ok(p) => p,
        Err(e) => return fail(&[e]),
    };
    // Symbol errors: duplicates, then undefined, each once per symbol in order of id.
    let mut errs = vec![];
    for s in 0..32 {
        let twice = objs
            .iter()
            .any(|o| o.defs.iter().filter(|d| d.0 == s).count() > 1);
        let globals = objs
            .iter()
            .flat_map(|o| &o.defs)
            .filter(|d| d.0 == s && d.1);
        if twice || globals.count() > 1 {
            errs.push((6, s));
        }
    }
    for s in 0..32 {
        let undefined = (0..objs.len()).any(|o| {
            objs[o].sec.iter().any(|sec| {
                sec.words
                    .iter()
                    .any(|w| w.syms().contains(&s) && lookup(&objs, o, s).is_none())
            })
        });
        if undefined {
            errs.push((7, s));
        }
    }
    if !errs.is_empty() {
        return fail(&errs);
    }
    // Layout: text, data, bss; within each, objects in order, each at its alignment.
    let mut start = vec![[0u32; 3]; objs.len()];
    let mut at = base;
    let mut first = [base; 3];
    let mut data_end = base;
    for k in 0..3 {
        for (o, ob) in objs.iter().enumerate() {
            at = at.next_multiple_of(ob.sec[k].align);
            start[o][k] = at;
            if o == 0 {
                first[k] = at;
            }
            at += ob.sec[k].size;
        }
        if k == 1 {
            data_end = at;
        }
    }
    let n = data_end - base;
    if n > MAX_IMAGE {
        return fail(&[(8, n)]);
    }
    let addr = |o: usize, s: u32| {
        let (d, k, off) = lookup(&objs, o, s).expect("resolved");
        start[d][k] + off
    };
    let mut image = vec![];
    let mut over = vec![];
    for k in 0..2 {
        let fill = if k == 0 { NOP } else { 0 };
        for (o, ob) in objs.iter().enumerate() {
            image.resize((start[o][k] - base) as usize, fill);
            for (i, w) in ob.sec[k].words.iter().enumerate() {
                let p = start[o][k] + i as u32;
                image.push(match *w {
                    Item::Lit(v) => v,
                    Item::Abs(s, a) => addr(o, s).wrapping_add(a),
                    Item::Diff(s, t) => addr(o, s).wrapping_sub(addr(o, t)),
                    Item::PcEnd(s) => addr(o, s).wrapping_sub(p + 1),
                    Item::Br(s) => {
                        let off = addr(o, s) as i64 - (p as i64 + 1);
                        if !(-128..=127).contains(&off) {
                            over.push((9, p));
                        }
                        0x1000_0000 | (off as u32 & 0xFF)
                    }
                    Item::Lda(r, s, a) => {
                        let v = addr(o, s).wrapping_add(a);
                        if v > 0xFFFF {
                            over.push((9, p));
                        }
                        0x3000_0000 | r << 16 | (v & 0xFFFF)
                    }
                });
            }
        }
    }
    if !over.is_empty() {
        return fail(&over);
    }
    let mut out = vec![0, n];
    out.extend(image);
    out.extend([first[0], first[1], first[2], at]);
    let mut map: Vec<(u32, u32)> = vec![];
    for (o, ob) in objs.iter().enumerate() {
        for d in ob.defs.iter().filter(|d| d.1) {
            map.push((start[o][d.2] + d.3, d.0));
        }
    }
    map.sort();
    out.push(map.len() as u32);
    out.extend(map.iter().flat_map(|m| [m.1, m.0]));
    out
}

/// Whether a case is within the text's limits.
pub fn within(c: &[u32]) -> bool {
    c.len() <= MAX_INPUT
}

// Directive codes, for writing cases.
const OBJ: u32 = 1;
const SECTION: u32 = 2;
const ALIGN: u32 = 3;
const LOCAL: u32 = 4;
const GLOBAL: u32 = 5;
const WORD: u32 = 6;
const SPACE: u32 = 7;
const ADDR: u32 = 8;
const DIFF: u32 = 9;
const NOPD: u32 = 10;
const BR: u32 = 11;
const CALL: u32 = 12;
const LDA: u32 = 13;
const LEA: u32 = 14;
const M1: u32 = u32::MAX;

/// The visible cases: the text's examples.
fn visible() -> Vec<Vec<u32>> {
    vec![
        vec![
            256, OBJ, GLOBAL, 1, CALL, 2, BR, 1, OBJ, ALIGN, 2, GLOBAL, 2, NOPD, SECTION, 1, LOCAL,
            1, ADDR, 1, 0,
        ],
        vec![
            0, OBJ, GLOBAL, 3, LOCAL, 3, BR, 7, BR, 7, OBJ, LOCAL, 7, GLOBAL, 9, LDA, 0, 4, 0, OBJ,
            GLOBAL, 9, CALL, 7,
        ],
        vec![
            16, OBJ, GLOBAL, 0, LEA, 1, 4, BR, 0, SECTION, 1, WORD, 7, ALIGN, 2, GLOBAL, 4, DIFF,
            4, 0, SECTION, 2, SPACE, 10, GLOBAL, 5, OBJ, LOCAL, 0, ADDR, 0, 3, SECTION, 2, ALIGN,
            3, GLOBAL, 6, SPACE, 1,
        ],
        vec![
            65530, OBJ, LDA, 1, 2, 3, BR, 3, LDA, 2, 2, M1, SECTION, 1, GLOBAL, 2, SPACE, 64,
            SPACE, 64, GLOBAL, 3,
        ],
        vec![0, OBJ, GLOBAL, 1, NOPD, SECTION, 1, NOPD, WORD, 5],
    ]
}

/// Hand-written cases: every error code with its check order, and the rules first tries
/// tend to miss.
fn edge() -> Vec<Vec<u32>> {
    let review = vec![
        // An empty section is still placed at its alignment, and the image runs to it.
        vec![0, OBJ, NOPD, OBJ, SECTION, 1, ALIGN, 4],
        // Before the first OBJ, error 4 comes before an operand out of range (3).
        vec![0, ALIGN, 99],
        vec![0, LOCAL, 40],
    ];
    let mut v = vec![
        // The base: missing, too large, the largest allowed with no object.
        vec![],
        vec![65536, OBJ],
        vec![65535],
        // Unknown directives: 0, 15, a huge one; they stop at once.
        vec![0, OBJ, 0, NOPD],
        vec![0, OBJ, NOPD, 15],
        vec![0, M1],
        // Truncated: an LDA cut short; truncation comes before "no object".
        vec![0, OBJ, NOPD, LDA, 1, 2],
        vec![0, LDA, 1],
        vec![0, OBJ, DIFF, 3],
        // No object yet: before a bad operand.
        vec![0, SECTION, 9],
        vec![7, WORD, 5, OBJ],
        // Bad operands, one per directive kind; a bad operand comes before a wrong section.
        vec![0, OBJ, SECTION, 3],
        vec![0, OBJ, ALIGN, 5],
        vec![0, OBJ, LOCAL, 32],
        vec![0, OBJ, NOPD, GLOBAL, 40],
        vec![0, OBJ, SPACE, 0],
        vec![0, OBJ, SPACE, 65],
        vec![0, OBJ, ADDR, 32, 0],
        vec![0, OBJ, DIFF, 1, 32],
        vec![0, OBJ, BR, 32],
        vec![0, OBJ, CALL, 99],
        vec![0, OBJ, LDA, 16, 0, 0],
        vec![0, OBJ, LEA, 1, 32],
        vec![0, OBJ, SECTION, 1, LDA, 16, 0, 0],
        // Wrong sections: an instruction in data, data words in bss.
        vec![0, OBJ, SECTION, 1, WORD, 1, CALL, 0],
        vec![0, OBJ, SECTION, 2, SPACE, 3, ALIGN, 1, LOCAL, 0, WORD, 0],
        vec![0, OBJ, SECTION, 2, ADDR, 0, 0],
        vec![0, OBJ, SECTION, 2, DIFF, 0, 0],
        vec![0, OBJ, SECTION, 1, LEA, 0, 0],
        // Every object starts in text, and SPACE is fine anywhere.
        vec![
            3, OBJ, SECTION, 2, SPACE, 2, OBJ, NOPD, SECTION, 1, SPACE, 2, SECTION, 0, SPACE, 1,
        ],
        // Duplicates: twice local in one object, local and global in one object, global in
        // two objects, three times (once in the list); locals in two objects are fine.
        vec![
            0, OBJ, LOCAL, 9, LOCAL, 9, GLOBAL, 2, NOPD, LOCAL, 2, OBJ, LOCAL, 4, GLOBAL, 7, OBJ,
            LOCAL, 4, GLOBAL, 7, OBJ, GLOBAL, 7, SECTION, 1, LOCAL, 1, OBJ, LOCAL, 1,
        ],
        // Undefined: another object's local, used many times, reported once, in order of id;
        // both symbols of a DIFF.
        vec![
            0, OBJ, LOCAL, 3, BR, 3, OBJ, BR, 3, CALL, 3, LDA, 0, 3, 0, SECTION, 1, DIFF, 12, 11,
            ADDR, 3, 0, OBJ, LEA, 0, 2,
        ],
        // A symbol both duplicate and undefined: duplicates come first.
        vec![0, OBJ, BR, 5, OBJ, LOCAL, 5, LOCAL, 5, BR, 1, OBJ, BR, 1],
        // Shadowing: object 0's local 4 hides object 1's global 4 in object 0 only.
        vec![
            100, OBJ, LOCAL, 4, NOPD, ADDR, 4, 0, OBJ, NOPD, NOPD, GLOBAL, 4, ADDR, 4, 0, OBJ,
            ADDR, 4, 0, BR, 4, CALL, 4,
        ],
        // A global used from its own object before and after it is defined, and a local
        // of the same id in a later object.
        vec![
            0, OBJ, BR, 6, NOPD, GLOBAL, 6, BR, 6, OBJ, BR, 6, LOCAL, 6, OBJ, CALL, 6,
        ],
        // Alignment: an unaligned base, a label before an ALIGN, an empty section with an
        // ALIGN still aligns where it is placed.
        vec![
            5, OBJ, ALIGN, 1, GLOBAL, 0, NOPD, LOCAL, 1, ALIGN, 2, GLOBAL, 2, BR, 1, BR, 2, OBJ,
            ALIGN, 3, GLOBAL, 3, BR, 0, SECTION, 1, ALIGN, 4, OBJ, SECTION, 1, GLOBAL, 5, WORD, 9,
        ],
        // Text padding is NOP, data padding is 0, also between text and data.
        vec![
            1, OBJ, NOPD, SECTION, 1, WORD, 1, ALIGN, 2, WORD, 2, OBJ, WORD, 3, ALIGN, 2, WORD, 4,
            SECTION, 1, ALIGN, 3, WORD, 5,
        ],
        // PC-relative: BR offsets 127 and -128 fit, LEA counts from the end of its 2 words.
        vec![
            0, OBJ, LOCAL, 0, BR, 1, SPACE, 64, SPACE, 62, BR, 0, LOCAL, 1, LEA, 3, 0, LEA, 4, 1,
            OBJ, GLOBAL, 2, LEA, 5, 2,
        ],
        // BR offsets 128 and -129 overflow, and an LDA; overflows are listed by address.
        vec![
            0, OBJ, GLOBAL, 0, BR, 1, SPACE, 64, SPACE, 63, BR, 0, LOCAL, 1, OBJ, GLOBAL, 7, LDA,
            0, 7, 65407, BR, 0, LDA, 1, 7, 65405, BR, 7,
        ],
        // LDA: the value is A(s) + k modulo 2^32; it overflows only after linking.
        vec![
            65520, OBJ, LDA, 1, 0, 11, LDA, 2, 0, 12, LDA, 3, 1, M1, LDA, 15, 1, 4294901776, OBJ,
            GLOBAL, 0, GLOBAL, 1, NOPD,
        ],
        vec![
            0, OBJ, LDA, 4, 1, 65528, LDA, 5, 1, 65529, LDA, 6, 1, 4294967289, OBJ, SECTION, 1,
            SPACE, 4, GLOBAL, 1,
        ],
        vec![65530, OBJ, LOCAL, 0, LDA, 1, 0, 5, LDA, 2, 0, 6],
        // A large base: the address alone overflows the LDA field.
        vec![65535, OBJ, LDA, 0, 0, 0, GLOBAL, 0, LDA, 0, 0, M1],
        // ADDR and DIFF wrap around.
        vec![
            10, OBJ, GLOBAL, 1, ADDR, 1, M1, ADDR, 1, 4294967286, DIFF, 1, 2, DIFF, 2, 1, GLOBAL,
            2, CALL, 2, LEA, 9, 1,
        ],
        // The map: globals by address, then id; bss and end-of-section symbols.
        vec![
            2, OBJ, GLOBAL, 9, GLOBAL, 3, NOPD, SECTION, 2, GLOBAL, 8, SPACE, 5, GLOBAL, 1, OBJ,
            GLOBAL, 0, SECTION, 1, GLOBAL, 4, SECTION, 2, GLOBAL, 2, LOCAL, 6,
        ],
        // Sections switched back and forth keep growing.
        vec![
            0, OBJ, WORD, 1, SECTION, 1, WORD, 2, SECTION, 0, WORD, 3, GLOBAL, 0, SECTION, 1, WORD,
            4, GLOBAL, 1, SECTION, 0, ADDR, 1, 0, SECTION, 1, ADDR, 0, 0,
        ],
        // Symbol errors come before a too-large image.
        vec![0, OBJ, BR, 2, SECTION, 1, SPACE, 64, SPACE, 64, SPACE, 64],
        // The image limit: 160 words fit; 161 do not, and error 8 comes before overflow.
        vec![
            0, OBJ, BR, 0, SECTION, 1, GLOBAL, 0, SPACE, 64, SPACE, 64, SPACE, 31, SECTION, 2,
            SPACE, 64,
        ],
        vec![
            0, OBJ, BR, 0, NOPD, SECTION, 1, SPACE, 64, SPACE, 64, SPACE, 31, GLOBAL, 0,
        ],
    ];
    // Eight objects: every one defines a local and a global and uses its neighbours'.
    let mut many = vec![40];
    for o in 0..8 {
        many.extend([
            OBJ,
            ALIGN,
            o % 3,
            GLOBAL,
            10 + o,
            LOCAL,
            o,
            BR,
            o,
            BR,
            10 + (o + 1) % 8,
        ]);
        many.extend([SECTION, 1, ADDR, 10 + (o + 3) % 8, o]);
    }
    v.push(many);
    v.extend(review);
    v
}

/// A random program of at most `MAX_INPUT` words: a few objects, mostly valid, with a few
/// symbols shared, shadowed, missing or defined twice.
fn seeded(rng: &mut Lcg) -> Vec<u32> {
    let base = match rng.next(5) {
        0 => 0,
        1 => rng.next(16),
        2 => 0xFF80 + rng.next(100),
        _ => rng.next(4000),
    };
    let mut v = vec![base];
    let nobj = 2 + rng.next(3);
    // Symbols 0-5 are global, each defined by one object; 6-9 are locals.
    let owner: Vec<u32> = (0..6).map(|_| rng.next(nobj)).collect();
    let budget = (MAX_INPUT - 6) / nobj as usize - 20;
    for o in 0..nobj {
        v.push(OBJ);
        let mut defined = [false; 10];
        let mut used = [false; 10];
        let mut sec = 0;
        let end = v.len() + budget;
        let sym = |rng: &mut Lcg, used: &mut [bool; 10]| {
            let s = match rng.next(80) {
                0 => rng.next(10),
                1..=50 => rng.next(6),
                _ => 6 + rng.next(4),
            };
            used[s as usize] = true;
            s
        };
        while v.len() < end {
            let d: Vec<u32> = match rng.next(26) {
                0..=1 => {
                    sec = rng.next(3);
                    vec![SECTION, sec]
                }
                2 => vec![ALIGN, rng.next(4)],
                3..=6 => {
                    let mut s = rng.next(10);
                    if s < 6 && owner[s as usize] != o && rng.next(4) != 0 {
                        s = 6 + rng.next(4);
                    }
                    if defined[s as usize] && rng.next(50) != 0 {
                        continue;
                    }
                    defined[s as usize] = true;
                    let g = s < 6 && owner[s as usize] == o;
                    vec![if g { GLOBAL } else { LOCAL }, s]
                }
                7 => vec![WORD, rng.next(1000)],
                8 => {
                    let n = if rng.next(6) == 0 { 40 } else { 4 };
                    vec![SPACE, 1 + rng.next(n)]
                }
                9 => {
                    let k = if rng.next(4) == 0 {
                        M1 - rng.next(5)
                    } else {
                        rng.next(9)
                    };
                    vec![ADDR, sym(rng, &mut used), k]
                }
                10 => vec![DIFF, sym(rng, &mut used), sym(rng, &mut used)],
                11..=12 => vec![NOPD],
                13..=17 => vec![BR, sym(rng, &mut used)],
                18..=19 => vec![CALL, sym(rng, &mut used)],
                20..=21 => {
                    let k = match rng.next(4) {
                        0 => M1 - rng.next(3),
                        1 => 65400 + rng.next(140),
                        _ => rng.next(20),
                    };
                    vec![LDA, rng.next(16), sym(rng, &mut used), k]
                }
                _ => vec![LEA, rng.next(16), sym(rng, &mut used)],
            };
            // Keep directives in the sections that allow them.
            let op = d[0];
            if (op >= NOPD && sec != 0) || (matches!(op, WORD | ADDR | DIFF) && sec == 2) {
                continue;
            }
            v.extend(d);
        }
        // Define this object's globals, and most locals it used, at the end.
        for s in 0..10u32 {
            let mine = s < 6 && owner[s as usize] == o;
            if !defined[s as usize] && (mine || (s >= 6 && used[s as usize] && rng.next(40) != 0)) {
                v.extend([if mine { GLOBAL } else { LOCAL }, s]);
            }
        }
    }
    v.truncate(MAX_INPUT - 4);
    // Sometimes end on a wrong directive, a bad operand or a cut-off one.
    match rng.next(12) {
        0 => v.push(15 + rng.next(9)),
        1 => v.extend([SECTION, 1, BR, 0]),
        2 => v.extend([LDA, 16 + rng.next(4), 0, 0]),
        3 => v.extend([LDA, 0]),
        _ => {}
    }
    v
}

/// The visible cases, then (if `hidden`) the edge cases and 16 seeded ones.
pub fn cases(hidden: bool) -> Vec<Vec<u32>> {
    let mut out = visible();
    if hidden {
        out.extend(edge());
        let mut rng = Lcg(0x11E4_2B5D);
        out.extend((0..16).map(|_| seeded(&mut rng)));
    }
    out
}

use super::Mutation;

pub const MUTATIONS: &[Mutation] = &[
    Mutation {
        lang: "A",
        file: "reloc.onu",
        from: "let d = a -% (at + 1);",
        to: "let d = a -% at;",
        why: "BR offset counted from the instruction's start, not its end",
    },
    Mutation {
        lang: "A",
        file: "reloc.onu",
        from: "return a -% (at + 1);",
        to: "return a -% at;",
        why: "LEA counted from the end of its first word, not of the instruction",
    },
    Mutation {
        lang: "A",
        file: "layout.onu",
        from: "at = round_up(at, objects::align_of(p, o, k));",
        to: "",
        why: "sections placed one after another, without their alignment",
    },
    Mutation {
        lang: "A",
        file: "symbols.onu",
        from: "        if d.obj == o && d.sym == s {\n            return Some(i);",
        to: "        if d.sym == s {\n            return Some(i);",
        why: "a local symbol is seen by every object",
    },
    Mutation {
        lang: "rust",
        file: "reloc.rs",
        from: "Item::PcEnd { s } => self.addr(from, s).wrapping_sub(p + 1),",
        to: "Item::PcEnd { s } => self.addr(from, s).wrapping_sub(p),",
        why: "LEA counted from the end of its first word, not of the instruction",
    },
    Mutation {
        lang: "rust",
        file: "symbols.rs",
        from: "if twice_in_one || globals > 1 {",
        to: "if twice_in_one {",
        why: "a global defined in two objects is not a duplicate",
    },
    Mutation {
        lang: "rust",
        file: "layout.rs",
        from: "at = round_up(at, sec.align);",
        to: "",
        why: "sections placed one after another, without their alignment",
    },
    Mutation {
        lang: "rust",
        file: "symbols.rs",
        from: "if let Some(d) = objects[from].find(symbol, false) {",
        to: "if let Some(d) = objects[from].find(symbol, true) {",
        why: "a local symbol does not hide a global one in its own object",
    },
    Mutation {
        lang: "python",
        file: "layout.py",
        from: "d = self.addr(o, w[1]) - (p + 1)",
        to: "d = self.addr(o, w[1]) - p",
        why: "BR offset counted from the instruction's start, not its end",
    },
    Mutation {
        lang: "python",
        file: "symbols.py",
        from: "return [(DUPLICATE, s) for s in sorted(dups)] + [(UNDEFINED, s) for s in sorted(undefined)]",
        to: "return sorted([(DUPLICATE, s) for s in dups] + [(UNDEFINED, s) for s in undefined], key=lambda e: e[1])",
        why: "symbol errors ordered by symbol, not duplicates first",
    },
    Mutation {
        lang: "python",
        file: "layout.py",
        from: "return (self.addr(o, w[1]) - self.addr(o, w[2])) & MASK",
        to: "return self.addr(o, w[1]) - self.addr(o, w[2])",
        why: "DIFF does not wrap modulo 2^32",
    },
    Mutation {
        lang: "python",
        file: "layout.py",
        from: "out.append(sec.fill())",
        to: "out.append(0)",
        why: "gaps between text sections padded with 0, not NOP",
    },
    Mutation {
        lang: "ts",
        file: "layout.ts",
        from: "if (x > 0xffff) overflows.push(p);",
        to: "if (w.k > 0xffff) overflows.push(p);",
        why: "LDA overflow checked on the addend at assembly, not on the linked value",
    },
    Mutation {
        lang: "ts",
        file: "layout.ts",
        from: "a[0] - b[0] || a[1] - b[1]",
        to: "a[0] - b[0]",
        why: "globals at the same address kept in definition order",
    },
    Mutation {
        lang: "ts",
        file: "reader.ts",
        from: "    if (objs.length === 0) throw new Stop(NO_OBJECT, at);\n    if (!operandsOk(op, a)) throw new Stop(BAD_OPERAND, at);",
        to: "    if (!operandsOk(op, a)) throw new Stop(BAD_OPERAND, at);\n    if (objs.length === 0) throw new Stop(NO_OBJECT, at);",
        why: "operand ranges checked before the missing object",
    },
    Mutation {
        lang: "ts",
        file: "symbols.ts",
        from: "if (seen.has(d.sym)) dups.add(d.sym);",
        to: "if (seen.has(d.sym) && d.global) dups.add(d.sym);",
        why: "a local defined twice in one object is not a duplicate",
    },
];
