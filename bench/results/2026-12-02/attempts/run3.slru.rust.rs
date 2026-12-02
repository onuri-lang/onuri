#[derive(Clone, Copy)]
struct Entry {
    id: u32,
    h: i32,
}

struct Seg {
    items: [Entry; 8],
    len: usize,
}

impl Seg {
    fn new() -> Seg {
        Seg { items: [Entry { id: 0, h: 0 }; 8], len: 0 }
    }
    fn find(&self, id: u32) -> Option<usize> {
        let mut i = 0;
        while i < self.len {
            if self.items[i].id == id {
                return Some(i);
            }
            i += 1;
        }
        None
    }
    fn remove(&mut self, idx: usize) -> Entry {
        let e = self.items[idx];
        let mut i = idx;
        while i + 1 < self.len {
            self.items[i] = self.items[i + 1];
            i += 1;
        }
        self.len -= 1;
        e
    }
    fn push(&mut self, e: Entry) {
        self.items[self.len] = e;
        self.len += 1;
    }
}

struct Cache {
    prob: Seg,
    prot: Seg,
    p: usize,
    q: usize,
    hits: u32,
    misses: u32,
    evictions: u32,
}

impl Cache {
    // evict LRU of probation
    fn evict(&mut self) {
        let e = self.prob.remove(0);
        host::file_close(e.h);
        self.evictions += 1;
    }
    // demote LRU of protected; returns number of evictions caused
    fn demote(&mut self) -> u32 {
        let e = self.prot.remove(0);
        self.prob.push(e);
        if self.prob.len > self.p {
            self.evict();
            1
        } else {
            0
        }
    }
    fn close_all(&mut self) -> u32 {
        let mut n = 0u32;
        let mut i = 0;
        while i < self.prob.len {
            host::file_close(self.prob.items[i].h);
            n += 1;
            i += 1;
        }
        self.prob.len = 0;
        i = 0;
        while i < self.prot.len {
            host::file_close(self.prot.items[i].h);
            n += 1;
            i += 1;
        }
        self.prot.len = 0;
        n
    }
}

fn main() {
    let n = host::input_len();
    if n < 2 {
        return;
    }
    let mut c = Cache {
        prob: Seg::new(),
        prot: Seg::new(),
        p: host::input(0) as usize,
        q: host::input(1) as usize,
        hits: 0,
        misses: 0,
        evictions: 0,
    };
    let mut i = 2u32;
    while i < n {
        let r = host::input(i);
        i += 1;
        if r < 100 {
            let h: i32;
            if let Some(idx) = c.prot.find(r) {
                let e = c.prot.remove(idx);
                c.prot.push(e);
                h = e.h;
                c.hits += 1;
            } else if let Some(idx) = c.prob.find(r) {
                let e = c.prob.remove(idx);
                if c.prot.len >= c.q {
                    c.demote();
                }
                c.prot.push(e);
                h = e.h;
                c.hits += 1;
            } else {
                c.misses += 1;
                if c.prob.len >= c.p {
                    c.evict();
                }
                let hh = host::file_open(r);
                c.prob.push(Entry { id: r, h: hh });
                h = hh;
            }
            host::output(host::file_read(h));
        } else if r < 200 {
            let id = r - 100;
            if let Some(idx) = c.prob.find(id) {
                let e = c.prob.remove(idx);
                host::file_close(e.h);
                host::output(1);
            } else if let Some(idx) = c.prot.find(id) {
                let e = c.prot.remove(idx);
                host::file_close(e.h);
                host::output(1);
            } else {
                host::output(0);
            }
        } else if r == 200 {
            let k = c.close_all();
            host::output(k);
        } else if r == 201 {
            host::output(c.prob.len as u32);
            host::output(c.prot.len as u32);
        } else if r >= 301 && r <= 304 {
            c.p = (r - 300) as usize;
            let mut k = 0u32;
            while c.prob.len > c.p {
                c.evict();
                k += 1;
            }
            host::output(k);
        } else if r >= 401 && r <= 404 {
            c.q = (r - 400) as usize;
            let mut k = 0u32;
            while c.prot.len > c.q {
                k += c.demote();
            }
            host::output(k);
        }
    }
    c.close_all();
    host::output(c.hits);
    host::output(c.misses);
    host::output(c.evictions);
}
