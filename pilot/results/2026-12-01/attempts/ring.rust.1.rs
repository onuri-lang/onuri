const CAP: usize = 8;

struct Queue {
    buf: [u32; CAP],
    head: usize,
    len: usize,
}

fn push(q: &mut Queue, v: u32) -> bool {
    if q.len == CAP {
        return false;
    }
    q.buf[(q.head + q.len) % CAP] = v;
    q.len += 1;
    true
}

fn pop(q: &mut Queue) -> Option<u32> {
    if q.len == 0 {
        return None;
    }
    let v = q.buf[q.head];
    q.head = (q.head + 1) % CAP;
    q.len -= 1;
    Some(v)
}

#[allow(unused_unsafe)]
fn main() {
    let mut q = Queue { buf: [0; CAP], head: 0, len: 0 };
    let n = unsafe { host::input_len() };
    for i in 0..n {
        let v = unsafe { host::input(i) };
        if v == 0 {
            let out = pop(&mut q).unwrap_or(4294967294);
            unsafe { host::output(out) };
        } else if !push(&mut q, v) {
            unsafe { host::output(4294967295) };
        }
    }
}
