struct File {
    h: i32,
}

impl File {
    fn open(id: u32) -> File {
        File { h: host::file_open(id) }
    }
    fn read(&self) -> u32 {
        host::file_read(self.h)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        host::file_close(self.h);
    }
}

fn archive(f: File) {
    drop(f);
}

fn main() {
    let n = host::input_len();
    let mut sum: u32 = 0;
    for i in 0..n {
        let f = File::open(host::input(i));
        sum = sum.wrapping_add(f.read());
        archive(f);
        host::output(sum);
    }
}
