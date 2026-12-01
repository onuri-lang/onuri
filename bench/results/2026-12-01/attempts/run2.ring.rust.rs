const CAP: usize = 8;

struct Ring {
    buf: [u32; CAP],
    head: usize,
    len: usize,
}

fn push(q: &mut Ring, v: u32) -> bool {
    if q.len == CAP {
        return false;
    }
    q.buf[(q.head + q.len) % CAP] = v;
    q.len += 1;
    true
}

fn pop(q: &mut Ring) -> Option<u32> {
    if q.len == 0 {
        return None;
    }
    let v = q.buf[q.head];
    q.head = (q.head + 1) % CAP;
    q.len -= 1;
    Some(v)
}

fn main() {
    let mut q = Ring { buf: [0; CAP], head: 0, len: 0 };
    let n = host::input_len();
    for i in 0..n {
        let v = host::input(i);
        if v == 0 {
            match pop(&mut q) {
                Some(x) => host::output(x),
                None => host::output(4294967294),
            }
        } else if !push(&mut q, v) {
            host::output(4294967295);
        }
    }
}
