struct File {
    h: i32,
}

impl Drop for File {
    fn drop(&mut self) {
        host::file_close(self.h);
    }
}

fn archive(_f: File) {}

fn main() {
    let mut sum = 0u32;
    for i in 0..host::input_len() {
        let f = File { h: host::file_open(host::input(i)) };
        sum += host::file_read(f.h);
        archive(f);
        host::output(sum);
    }
}
