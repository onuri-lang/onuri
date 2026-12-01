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
        let n = self.msg[self.pos] as usize;
        let start = self.pos + 1;
        self.pos = start + n;
        &self.msg[start..start + n]
    }
}

fn main() {
    let mut buf = [0u32; 40];
    let len = (host::input_len() as usize).min(40);
    for i in 0..len {
        buf[i] = host::input(i as u32);
    }
    let mut r = Reader::new(&buf[..len]);
    let mut count: u32 = 0;
    while !r.done() {
        let tok = r.next();
        host::output(tok.iter().sum());
        count += 1;
    }
    host::output(count);
}
