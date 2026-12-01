#![allow(unused_unsafe)]

struct File {
    h: i32,
}

impl File {
    fn open(id: u32) -> File {
        File { h: unsafe { host::file_open(id) } }
    }
    fn read(&self) -> u32 {
        unsafe { host::file_read(self.h) }
    }
}

impl Drop for File {
    fn drop(&mut self) {
        unsafe { host::file_close(self.h) }
    }
}

fn archive(f: File) {
    drop(f);
}

fn main() {
    let n = unsafe { host::input_len() };
    let mut sum: u32 = 0;
    for i in 0..n {
        let id = unsafe { host::input(i) };
        let f = File::open(id);
        sum = sum.wrapping_add(f.read());
        archive(f);
        unsafe { host::output(sum) };
    }
}
