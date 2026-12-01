// Pilot runtime for Rust submissions (the reference language in RFC-0001's pilot).
//
// The grader compiles the submission as the crate root with `#![no_main] ` put in front of its
// first line (so line numbers stay the same) and `mod pilot_rt; use pilot_rt::host;` added at
// the end. This file is `pilot_rt.rs`: it defines the C `main`, which reads the input, calls
// the submission's `main` while counting heap allocations, and writes the results to the file
// named by `PILOT_OUT`. The counters are private to this module.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

static COUNTING: AtomicBool = AtomicBool::new(false);
static HEAP: AtomicU64 = AtomicU64::new(0);

#[allow(dead_code)]
pub mod host {
    use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::SeqCst};

    const CAP: usize = 256;
    static INPUT: [AtomicU32; CAP] = [const { AtomicU32::new(0) }; CAP];
    static INPUT_LEN: AtomicUsize = AtomicUsize::new(0);
    // Trace entries: (kind << 32) | value, kind 0 = out, 1 = close, 2 = open, 3 = send.
    static TRACE: [AtomicU64; CAP] = [const { AtomicU64::new(0) }; CAP];
    static TRACE_LEN: AtomicUsize = AtomicUsize::new(0);
    // Open files by handle - 1: id + 1, or 0 when not open.
    static OPEN: [AtomicU64; CAP] = [const { AtomicU64::new(0) }; CAP];
    static OPENED: AtomicUsize = AtomicUsize::new(0);

    pub(super) fn fail(msg: &str) -> ! {
        super::COUNTING.store(false, SeqCst);
        eprintln!("{msg}");
        std::process::exit(3)
    }

    fn record(kind: u64, v: u32) {
        let i = TRACE_LEN.fetch_add(1, SeqCst);
        if i >= CAP {
            fail("too many outputs");
        }
        TRACE[i].store(kind << 32 | v as u64, SeqCst);
    }

    pub(super) fn set_input(v: &[u32]) {
        if v.len() > CAP {
            fail("input too long");
        }
        for (i, x) in v.iter().enumerate() {
            INPUT[i].store(*x, SeqCst);
        }
        INPUT_LEN.store(v.len(), SeqCst);
    }

    /// The trace as `out V` / `close ID` lines; errors if a file is still open.
    pub(super) fn finish() -> String {
        let open = (0..OPENED.load(SeqCst).min(CAP))
            .filter(|&h| OPEN[h].load(SeqCst) != 0)
            .count();
        if open > 0 {
            fail(&format!("{open} file(s) or connection(s) were never closed"));
        }
        let mut s = String::new();
        for t in &TRACE[..TRACE_LEN.load(SeqCst)] {
            let t = t.load(SeqCst);
            let kind = ["out", "close", "open", "send"][(t >> 32) as usize];
            s += &format!("{kind} {}\n", t as u32);
        }
        s
    }

    pub fn input_len() -> u32 {
        INPUT_LEN.load(SeqCst) as u32
    }

    pub fn input(i: u32) -> u32 {
        let len = INPUT_LEN.load(SeqCst);
        if i as usize >= len {
            fail(&format!("input({i}) is out of range (len {len})"));
        }
        INPUT[i as usize].load(SeqCst)
    }

    pub fn output(v: u32) {
        record(0, v);
    }

    /// Opens file `id` and gives its handle.
    pub fn file_open(id: u32) -> i32 {
        let h = OPENED.fetch_add(1, SeqCst);
        if h >= CAP {
            fail("too many files opened");
        }
        OPEN[h].store(id as u64 + 1, SeqCst);
        h as i32 + 1
    }

    fn slot(h: i32, what: &str) -> usize {
        let i = (h as i64 - 1) as usize;
        if i >= OPENED.load(SeqCst).min(CAP) || OPEN[i].load(SeqCst) == 0 {
            fail(&format!("{what} on handle {h}, which is not open"));
        }
        i
    }

    /// The file's value: id * 3 + 1.
    pub fn file_read(h: i32) -> u32 {
        let id = (OPEN[slot(h, "file_read")].load(SeqCst) - 1) as u32;
        id.wrapping_mul(3).wrapping_add(1)
    }

    /// Opens connection `id` and gives its handle (handles are shared with files).
    pub fn conn_open(id: u32) -> i32 {
        record(2, id);
        file_open(id)
    }

    pub fn conn_send(h: i32, v: u32) {
        slot(h, "conn_send");
        record(3, v);
    }

    pub fn conn_close(h: i32) {
        let i = slot(h, "conn_close");
        let id = (OPEN[i].swap(0, SeqCst) - 1) as u32;
        record(1, id);
    }

    pub fn file_close(h: i32) {
        let i = slot(h, "file_close");
        let id = (OPEN[i].swap(0, SeqCst) - 1) as u32;
        record(1, id);
    }
}

struct CountingAlloc;

unsafe impl std::alloc::GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        if COUNTING.load(SeqCst) {
            HEAP.fetch_add(1, SeqCst);
        }
        unsafe { std::alloc::System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        unsafe { std::alloc::System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[unsafe(no_mangle)]
extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    use std::process::Termination;
    let input: Vec<u32> = std::env::args()
        .skip(1)
        .map(|a| a.parse().expect("numeric input"))
        .collect();
    host::set_input(&input);
    drop(input);
    // Open the results file and forget its name before the submission runs.
    let mut out = std::fs::File::create(std::env::var("PILOT_OUT").expect("PILOT_OUT"))
        .expect("results file");
    std::env::remove_var("PILOT_OUT");
    // One line per panic, naming the submission's own line.
    std::panic::set_hook(Box::new(|info| {
        COUNTING.store(false, SeqCst);
        let p = info.payload();
        let msg = p
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| p.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        match info.location() {
            Some(l) => eprintln!("panicked at {}:{}: {msg}", l.file(), l.line()),
            None => eprintln!("panicked: {msg}"),
        }
    }));
    // Set up stdout's buffer and stderr's lock now (stdout is discarded), so debug printing
    // is not counted as heap use.
    print!(" ");
    eprint!("");
    COUNTING.store(true, SeqCst);
    let r = std::panic::catch_unwind(|| crate::main());
    COUNTING.store(false, SeqCst);
    let Ok(r) = r else {
        std::process::exit(101);
    };
    if r.report() != std::process::ExitCode::SUCCESS {
        host::fail("`main` returned an error");
    }
    let trace = host::finish();
    let done = format!("{trace}heap {}\nend\n", HEAP.load(SeqCst));
    std::io::Write::write_all(&mut out, done.as_bytes()).expect("write results");
    0
}
