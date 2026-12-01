struct Reader<'a> {
    msg: &'a [u32],
    pos: usize,
}

impl<'a> Reader<'a> {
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
    let n = host::input_len() as usize;
    let mut msg = [0u32; 40];
    for i in 0..n {
        msg[i] = host::input(i as u32);
    }
    let mut r = Reader { msg: &msg[..n], pos: 0 };
    let mut count = 0;
    while !r.done() {
        host::output(r.next().iter().sum());
        count += 1;
    }
    host::output(count);
}
