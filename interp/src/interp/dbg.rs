//! Debug-only run-time checks for the borrow-checker soundness fuzzer
//! (the `fuzz-borrow` crate, `oir-fuzz-borrow`). They are off unless a run calls
//! [`Machine::enable_debug_checks`](super::Machine::enable_debug_checks); a normal run never
//! creates this state, so its behaviour and speed do not change.
//!
//! A program the frontend accepts must never trip one of these. Each is a fault no safe
//! program can cause, on top of the interpreter's own `use after free`:
//!
//! - **Stale reads (buffer generation and length).** After a call to a std collection method
//!   (`@FixedVec<u32, 4>.clear`, `@Vec<u32>.truncate`, …) the element slots past the
//!   collection's length are *dead*; a later write makes a slot live again. Reading a dead
//!   slot is a read through a view formed before the collection shrank. A reallocated or
//!   dropped buffer is freed, so reading it is the existing `use after free`.
//! - **Scope ends.** The stack objects of a call are freed when it returns, so a view of a
//!   callee's local that outlived the call (`view_store_escape`) is a use after scope end.
//! - **Alias stamps** (a small, tree-borrows-like model). The fuzzer names the reference
//!   parameters of each function ([`DebugChecks::protect`]); every call tags the pointer it
//!   passes with a fresh tag that remembers the tag it was derived from, the memory it covers
//!   and the time it was made. Tags travel with the pointer value through `elem.addr`,
//!   `field.addr`, loads and stores. Then:
//!   - a read through a `&` tag of a slot written (or killed) after the tag was made is a
//!     stale read: something changed the memory while a shared borrow of it was live;
//!   - a write through a `&` tag is a write through a shared view;
//!   - while a call with a `&mut` parameter runs, an access to the memory that parameter
//!     covers through a pointer not derived from it is an alias of a unique borrow.
//!
//!   The model assumes `&` gives no interior mutability: nothing may change memory a live `&`
//!   view covers. That holds for the subset the fuzzer generates (no `Atomic` behind `&`, no
//!   `Ring`, whose methods are atomic); a program that writes through `&Atomic<T>` would be a
//!   false alarm here.

use std::collections::{HashMap, HashSet};

/// What the debug checks need from the program besides its IR.
#[derive(Debug, Clone, Default)]
pub struct DebugChecks {
    /// For each IR function (`@f`), the reference parameters each call tags.
    pub protect: HashMap<String, Vec<Protect>>,
}

/// A reference parameter: `ptr` is its IR parameter (`%arg.s`), `len` the length parameter
/// of a view (`%arg.s.len`), and `unique` whether it is `&mut`.
#[derive(Debug, Clone)]
pub struct Protect {
    pub ptr: String,
    pub len: Option<String>,
    pub unique: bool,
}

/// A borrow tag. Tag ids start at 1 (0 is "untagged").
struct Tag {
    parent: u32,
    unique: bool,
    /// The clock when the borrow began; for a `&` tag derived from another `&` tag, the
    /// parent's (a reborrow of a shared borrow is as old as it).
    stamp: u64,
    obj: usize,
    lo: u64,
    hi: u64,
    func: String,
}

/// The most tags one run makes; past it calls stop tagging (the checks stay sound, they only
/// see less).
const MAX_TAGS: usize = 1 << 20;

#[derive(Default)]
pub(super) struct Dbg {
    cfg: DebugChecks,
    clock: u64,
    /// The clock of each slot's last write or kill.
    wepoch: HashMap<(usize, usize), u64>,
    dead: HashSet<(usize, usize)>,
    tags: Vec<Tag>,
    /// The `&mut` tags of the calls now running.
    live_unique: Vec<u32>,
    /// The stack objects of each running call (innermost last).
    pub frames: Vec<Vec<usize>>,
    /// Stack objects freed when their call returned.
    pub scope_freed: HashSet<usize>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Access {
    Read,
    Write,
    /// The source of `copy.bytes`: a dead slot may be copied (a fixed collection moved whole).
    Copy,
}

impl Dbg {
    pub fn new(cfg: DebugChecks) -> Self {
        Dbg {
            cfg,
            frames: vec![Vec::new()],
            ..Dbg::default()
        }
    }

    fn tag(&self, t: u32) -> &Tag {
        &self.tags[t as usize - 1]
    }

    /// Whether `t` is `anc` or was derived from it.
    fn descends(&self, mut t: u32, anc: u32) -> bool {
        while t != 0 {
            if t == anc {
                return true;
            }
            t = self.tag(t).parent;
        }
        false
    }

    /// Check one access to slot `i` of object `o` through a pointer with tag `tag`.
    pub fn check(&self, tag: u32, o: usize, i: usize, a: Access) -> Result<(), String> {
        if a == Access::Read && self.dead.contains(&(o, i)) {
            return Err(
                "debug check: stale read: the slot is past its collection's current length (a view formed before the collection shrank)"
                    .into(),
            );
        }
        if a == Access::Write {
            // A `&mut` borrow made from a `&` one writes through a shared view too.
            let mut p = tag;
            while p != 0 {
                let t = self.tag(p);
                if !t.unique {
                    return Err(format!(
                        "debug check: write through a shared view (`&` parameter of `{}`)",
                        t.func
                    ));
                }
                p = t.parent;
            }
        }
        if tag != 0 && a == Access::Read {
            let t = self.tag(tag);
            if !t.unique && self.wepoch.get(&(o, i)).is_some_and(|&w| w > t.stamp) {
                return Err(format!(
                    "debug check: stale read through a shared view (`&` parameter of `{}`): the memory was changed while the view was live",
                    t.func
                ));
            }
        }
        for &u in &self.live_unique {
            let t = self.tag(u);
            if t.obj == o && (t.lo..t.hi).contains(&(i as u64)) && !self.descends(tag, u) {
                return Err(format!(
                    "debug check: alias of a unique borrow: memory lent to the `&mut` parameter of `{}` is {} through another path while that call runs",
                    t.func,
                    if a == Access::Write {
                        "written"
                    } else {
                        "read"
                    }
                ));
            }
        }
        Ok(())
    }

    /// Slot `i` of `o` was written: it is live and newer than every tag made before now.
    pub fn wrote(&mut self, o: usize, i: usize) {
        self.clock += 1;
        self.wepoch.insert((o, i), self.clock);
        self.dead.remove(&(o, i));
    }

    /// `copy.bytes` copied a slot: the destination is dead when the source was.
    pub fn copied(&mut self, src: (usize, usize), dst: (usize, usize)) {
        self.wrote(dst.0, dst.1);
        if self.dead.contains(&src) {
            self.dead.insert(dst);
        }
    }

    /// Slots `lo..hi` of `o` no longer hold an element.
    pub fn kill(&mut self, o: usize, lo: usize, hi: usize) {
        for i in lo..hi {
            if self.dead.insert((o, i)) {
                self.clock += 1;
                self.wepoch.insert((o, i), self.clock);
            }
        }
    }

    pub fn protects(&self, f: &str) -> Option<Vec<Protect>> {
        self.cfg.protect.get(f).cloned()
    }

    /// A new tag derived from `parent` for `lo..hi` of `obj`; `None` past [`MAX_TAGS`].
    pub fn new_tag(
        &mut self,
        parent: u32,
        unique: bool,
        obj: usize,
        lo: u64,
        hi: u64,
        func: &str,
    ) -> Option<u32> {
        if self.tags.len() >= MAX_TAGS {
            return None;
        }
        let stamp = if !unique && parent != 0 && !self.tag(parent).unique {
            self.tag(parent).stamp
        } else {
            self.clock
        };
        self.tags.push(Tag {
            parent,
            unique,
            stamp,
            obj,
            lo,
            hi,
            func: func.to_string(),
        });
        let t = self.tags.len() as u32;
        if unique {
            self.live_unique.push(t);
        }
        Some(t)
    }

    /// The calls that made these `&mut` tags returned.
    pub fn end_unique(&mut self, ts: &[u32]) {
        self.live_unique.retain(|u| !ts.contains(u));
    }
}
