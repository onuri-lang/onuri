struct Ring {
    buf: [u32; 8],
    head: usize,
    count: usize,
}

fn push(q: &mut Ring, v: u32) -> bool {
    if q.count == 8 {
        return false;
    }
    q.buf[(q.head + q.count) % 8] = v;
    q.count += 1;
    true
}

fn pop(q: &mut Ring) -> Option<u32> {
    if q.count == 0 {
        return None;
    }
    let v = q.buf[q.head];
    q.head = (q.head + 1) % 8;
    q.count -= 1;
    Some(v)
}

fn main() {
    let mut q = Ring { buf: [0; 8], head: 0, count: 0 };
    for i in 0..host::input_len() {
        let v = host::input(i);
        if v == 0 {
            host::output(pop(&mut q).unwrap_or(4294967294));
        } else if !push(&mut q, v) {
            host::output(4294967295);
        }
    }
}
