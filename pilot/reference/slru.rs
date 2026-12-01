/// A cached file: its id and the handle it was opened with.
#[derive(Clone, Copy, Default)]
struct Entry {
    id: u32,
    handle: i32,
}

/// One segment, least recently used first. Room for 5: probation may hold P + 1 files for a
/// moment while a demotion settles.
struct Segment {
    entries: [Entry; 5],
    len: usize,
    cap: usize,
}

impl Segment {
    fn new(cap: usize) -> Segment {
        Segment {
            entries: [Entry::default(); 5],
            len: 0,
            cap,
        }
    }

    fn find(&self, id: u32) -> Option<usize> {
        self.entries[..self.len].iter().position(|e| e.id == id)
    }

    fn remove(&mut self, i: usize) -> Entry {
        let e = self.entries[i];
        self.entries.copy_within(i + 1..self.len, i);
        self.len -= 1;
        e
    }

    fn push_mru(&mut self, e: Entry) {
        self.entries[self.len] = e;
        self.len += 1;
    }

    fn is_full(&self) -> bool {
        self.len == self.cap
    }

    fn over(&self) -> bool {
        self.len > self.cap
    }

    /// Closes every file, LRU first; gives how many were closed.
    fn close_all(&mut self) -> u32 {
        for e in &self.entries[..self.len] {
            host::file_close(e.handle);
        }
        let n = self.len as u32;
        self.len = 0;
        n
    }
}

struct Cache {
    probation: Segment,
    protected: Segment,
    hits: u32,
    misses: u32,
    evictions: u32,
}

impl Cache {
    fn new(p: usize, q: usize) -> Cache {
        Cache {
            probation: Segment::new(p),
            protected: Segment::new(q),
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    fn evict(&mut self) {
        let e = self.probation.remove(0);
        host::file_close(e.handle);
        self.evictions += 1;
    }

    /// Moves the protected LRU file to probation's MRU end; gives the number of evictions.
    fn demote(&mut self) -> u32 {
        let e = self.protected.remove(0);
        self.probation.push_mru(e);
        if self.probation.over() {
            self.evict();
            1
        } else {
            0
        }
    }

    /// Gets file `id` and gives its handle.
    fn get(&mut self, id: u32) -> i32 {
        if let Some(i) = self.protected.find(id) {
            let e = self.protected.remove(i);
            self.protected.push_mru(e);
            self.hits += 1;
            return e.handle;
        }
        if let Some(i) = self.probation.find(id) {
            let e = self.probation.remove(i);
            if self.protected.is_full() {
                self.demote();
            }
            self.protected.push_mru(e);
            self.hits += 1;
            return e.handle;
        }
        if self.probation.is_full() {
            self.evict();
        }
        let handle = host::file_open(id);
        self.probation.push_mru(Entry { id, handle });
        self.misses += 1;
        handle
    }

    fn invalidate(&mut self, id: u32) -> bool {
        for seg in [&mut self.probation, &mut self.protected] {
            if let Some(i) = seg.find(id) {
                let e = seg.remove(i);
                host::file_close(e.handle);
                return true;
            }
        }
        false
    }

    fn flush(&mut self) -> u32 {
        self.probation.close_all() + self.protected.close_all()
    }

    fn resize_probation(&mut self, p: usize) -> u32 {
        self.probation.cap = p;
        let mut n = 0;
        while self.probation.over() {
            self.evict();
            n += 1;
        }
        n
    }

    fn resize_protected(&mut self, q: usize) -> u32 {
        self.protected.cap = q;
        let mut n = 0;
        while self.protected.over() {
            n += self.demote();
        }
        n
    }
}

fn main() {
    let p = host::input(0) as usize;
    let q = host::input(1) as usize;
    let mut cache = Cache::new(p, q);
    for k in 2..host::input_len() {
        let r = host::input(k);
        match r {
            0..=99 => {
                let h = cache.get(r);
                host::output(host::file_read(h));
            }
            100..=199 => {
                let found = cache.invalidate(r - 100);
                host::output(found as u32);
            }
            200 => {
                let n = cache.flush();
                host::output(n);
            }
            201 => {
                host::output(cache.probation.len as u32);
                host::output(cache.protected.len as u32);
            }
            301..=304 => {
                let n = cache.resize_probation((r - 300) as usize);
                host::output(n);
            }
            _ => {
                let n = cache.resize_protected((r - 400) as usize);
                host::output(n);
            }
        }
    }
    cache.flush();
    host::output(cache.hits);
    host::output(cache.misses);
    host::output(cache.evictions);
}
