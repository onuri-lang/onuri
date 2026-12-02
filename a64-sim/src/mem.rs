//! A sparse 64-bit address space of 4 KiB pages with Linux `PROT_*`
//! permissions. Page contents are allocated on first write, so large
//! reservations (the stack, big `mmap`s) cost one table entry per page.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

pub const PAGE: u64 = 4096;
pub const PROT_READ: u8 = 1;
pub const PROT_WRITE: u8 = 2;
pub const PROT_EXEC: u8 = 4;

/// Mapped pages are capped (4 GiB of address space) so that a runaway
/// `mmap` or `brk` loop fails with ENOMEM instead of exhausting the host.
pub const MAX_PAGES: u64 = 1 << 20;

/// The page number is already a good hash.
#[derive(Default)]
pub struct PageHasher(u64);

impl Hasher for PageHasher {
    fn finish(&self) -> u64 {
        self.0.wrapping_mul(0x9E37_79B9_7F4A_7C15)
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 << 8) | u64::from(b);
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

struct Page {
    prot: u8,
    data: Option<Box<[u8; PAGE as usize]>>,
}

/// The effective permissions of a page: on arm64 Linux a writable page is
/// also readable (PROT_WRITE alone maps as read/write).
fn readable(prot: u8) -> u8 {
    if prot & PROT_WRITE != 0 {
        prot | PROT_READ
    } else {
        prot
    }
}

#[derive(Default)]
pub struct Memory {
    pages: HashMap<u64, Page, BuildHasherDefault<PageHasher>>,
    /// Pages narrowed by [`Memory::bound_exact`]: only these byte ranges of them
    /// are accessible.
    exact: HashMap<u64, Vec<(u64, u64)>, BuildHasherDefault<PageHasher>>,
}

/// Rounds `x` up to a page boundary (`None` on overflow).
pub fn page_up(x: u64) -> Option<u64> {
    x.checked_add(PAGE - 1).map(|v| v & !(PAGE - 1))
}

pub fn page_down(x: u64) -> u64 {
    x & !(PAGE - 1)
}

/// The page numbers of `[start, start + len)`, both page-aligned.
fn page_range(start: u64, len: u64) -> std::ops::Range<u64> {
    start / PAGE..(start + len) / PAGE
}

impl Memory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn mapped_pages(&self) -> u64 {
        self.pages.len() as u64
    }

    /// The protection of the page holding `addr`, if it is mapped.
    pub fn prot(&self, addr: u64) -> Option<u8> {
        self.pages.get(&(addr / PAGE)).map(|p| p.prot)
    }

    /// True if no page of the aligned range is mapped.
    pub fn is_free(&self, start: u64, len: u64) -> bool {
        page_range(start, len).all(|p| !self.pages.contains_key(&p))
    }

    /// Maps the aligned range as fresh zero pages, replacing what was there.
    /// False (and nothing changes) if it would pass [`MAX_PAGES`].
    pub fn map(&mut self, start: u64, len: u64, prot: u8) -> bool {
        let range = page_range(start, len);
        let new = range
            .clone()
            .filter(|p| !self.pages.contains_key(p))
            .count() as u64;
        if self.mapped_pages() + new > MAX_PAGES {
            return false;
        }
        for p in range {
            self.pages.insert(p, Page { prot, data: None });
            self.exact.remove(&p);
        }
        true
    }

    /// Like [`Memory::map`] but keeps existing pages and their contents,
    /// adding `prot` to their permissions (two ELF segments may share a page).
    pub fn map_merge(&mut self, start: u64, len: u64, prot: u8) -> bool {
        let range = page_range(start, len);
        let new = range
            .clone()
            .filter(|p| !self.pages.contains_key(p))
            .count() as u64;
        if self.mapped_pages() + new > MAX_PAGES {
            return false;
        }
        for p in range {
            self.pages
                .entry(p)
                .or_insert(Page {
                    prot: 0,
                    data: None,
                })
                .prot |= prot;
        }
        true
    }

    pub fn unmap(&mut self, start: u64, len: u64) {
        for p in page_range(start, len) {
            self.pages.remove(&p);
            self.exact.remove(&p);
        }
    }

    /// Makes `[start, start + len)` (on mapped pages) accessible byte-exactly: on
    /// each page it touches, an access outside every such range faults, as an
    /// access outside a C object would on a host with a byte-granular checker.
    /// A test host uses it to bound foreign C objects smaller than a page.
    pub fn bound_exact(&mut self, start: u64, len: u64) {
        if len == 0 {
            return;
        }
        let end = start + len;
        for p in start / PAGE..=(end - 1) / PAGE {
            self.exact.entry(p).or_default().push((start, end));
        }
    }

    /// The first address of `[addr, addr + len)` outside the exact ranges of a
    /// narrowed page, if any.
    fn outside_exact(&self, addr: u64, len: usize) -> Option<u64> {
        if self.exact.is_empty() {
            return None;
        }
        let mut done = 0;
        while done < len {
            let a = addr.wrapping_add(done as u64);
            let n = (PAGE - a % PAGE).min((len - done) as u64);
            if let Some(rs) = self.exact.get(&(a / PAGE)) {
                // Cover `[a, a + n)` with the page's ranges.
                let (mut x, end) = (a as u128, a as u128 + n as u128);
                while x < end {
                    match rs.iter().find(|&&(s, e)| s as u128 <= x && x < e as u128) {
                        Some(&(_, e)) => x = e as u128,
                        None => return Some(x as u64),
                    }
                }
            }
            done += n as usize;
        }
        None
    }

    /// Changes the protection of the aligned range; false if any page in it
    /// is unmapped (then nothing changes), as `mprotect` gives ENOMEM.
    pub fn protect(&mut self, start: u64, len: u64, prot: u8) -> bool {
        let range = page_range(start, len);
        if range.clone().any(|p| !self.pages.contains_key(&p)) {
            return false;
        }
        for p in range {
            if let Some(page) = self.pages.get_mut(&p) {
                page.prot = prot;
            }
        }
        true
    }

    /// Reads `buf.len()` bytes at `addr` from pages that grant `need`.
    /// On failure returns the first address that is unmapped or lacks the
    /// permission (`buf` may then be partly filled).
    pub fn read(&self, addr: u64, buf: &mut [u8], need: u8) -> Result<(), u64> {
        if let Some(a) = self.outside_exact(addr, buf.len()) {
            return Err(a);
        }
        let mut done = 0;
        while done < buf.len() {
            let a = addr.wrapping_add(done as u64);
            let off = (a % PAGE) as usize;
            let n = (PAGE as usize - off).min(buf.len() - done);
            match self.pages.get(&(a / PAGE)) {
                Some(p) if readable(p.prot) & need == need => match &p.data {
                    Some(d) => buf[done..done + n].copy_from_slice(&d[off..off + n]),
                    None => buf[done..done + n].fill(0),
                },
                _ => return Err(a),
            }
            done += n;
        }
        Ok(())
    }

    /// Writes `buf` at `addr`. With `force` the page permissions are ignored
    /// (the loader filling a read-only segment); unmapped pages still fail.
    /// On failure returns the first bad address; earlier pages are written.
    pub fn write(&mut self, addr: u64, buf: &[u8], force: bool) -> Result<(), u64> {
        // Check first so that a failing access is not partly done (enough
        // for accesses of up to a page; longer syscall buffers may be).
        if let Some(a) = self.outside_exact(addr, buf.len()) {
            return Err(a);
        }
        let last = addr.wrapping_add(buf.len() as u64).wrapping_sub(1);
        for a in [addr, last] {
            if buf.is_empty() {
                break;
            }
            match self.pages.get(&(a / PAGE)) {
                Some(p) if force || p.prot & PROT_WRITE != 0 => {}
                _ => return Err(page_down(a).max(addr)),
            }
        }
        let mut done = 0;
        while done < buf.len() {
            let a = addr.wrapping_add(done as u64);
            let off = (a % PAGE) as usize;
            let n = (PAGE as usize - off).min(buf.len() - done);
            match self.pages.get_mut(&(a / PAGE)) {
                Some(p) if force || p.prot & PROT_WRITE != 0 => {
                    let d = p.data.get_or_insert_with(|| Box::new([0; PAGE as usize]));
                    d[off..off + n].copy_from_slice(&buf[done..done + n]);
                }
                _ => return Err(a),
            }
            done += n;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_exact_narrows_a_page_to_its_objects() {
        let mut m = Memory::new();
        assert!(m.map(0x10000, PAGE, PROT_READ | PROT_WRITE));
        m.bound_exact(0x10010, 16);
        m.bound_exact(0x10020, 8);
        let mut b = [0u8; 8];
        assert!(m.write(0x10010, &[1; 24], false).is_ok());
        assert!(m.read(0x10020, &mut b, PROT_READ).is_ok());
        assert_eq!(m.read(0x10024, &mut b, PROT_READ), Err(0x10028));
        assert_eq!(m.write(0x1000c, &[0; 8], false), Err(0x1000c));
        assert_eq!(m.read(0x10800, &mut b, PROT_READ), Err(0x10800));
        // Unmapping drops the bounds with the page; a fresh mapping is whole again.
        m.unmap(0x10000, PAGE);
        assert!(m.map(0x10000, PAGE, PROT_READ | PROT_WRITE));
        assert!(m.read(0x10800, &mut b, PROT_READ).is_ok());
    }
}
