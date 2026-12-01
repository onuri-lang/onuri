struct Reader<'a> {
    msg: &'a [u32],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(msg: &'a [u32]) -> Self {
        Reader { msg, pos: 0 }
    }

    fn done(&self) -> bool {
        self.pos >= self.msg.len()
    }

    fn next(&mut self) -> &'a [u32] {
        let msg: &'a [u32] = self.msg;
        let n = msg[self.pos] as usize;
        let start = self.pos + 1;
        self.pos = start + n;
        &msg[start..start + n]
    }
}

#[allow(unused_unsafe)]
fn main() {
    let mut buf = [0u32; 40];
    let len = unsafe { host::input_len() } as usize;
    let len = if len > 40 { 40 } else { len };
    for i in 0..len {
        buf[i] = unsafe { host::input(i as u32) };
    }
    let mut r = Reader::new(&buf[..len]);
    let mut count: u32 = 0;
    while !r.done() {
        let tok = r.next();
        let mut sum: u32 = 0;
        for &v in tok {
            sum += v;
        }
        unsafe { host::output(sum) };
        count += 1;
    }
    unsafe { host::output(count) };
}
