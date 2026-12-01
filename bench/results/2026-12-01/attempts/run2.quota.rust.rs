#![allow(unused_unsafe)]

struct File(i32);

impl File {
    fn open(id: u32) -> File {
        File(unsafe { host::file_open(id) })
    }
    fn read(&self) -> u32 {
        unsafe { host::file_read(self.0) }
    }
}

impl Drop for File {
    fn drop(&mut self) {
        unsafe { host::file_close(self.0) }
    }
}

fn main() {
    let n = unsafe { host::input_len() };
    if n == 0 {
        return;
    }
    let limit = unsafe { host::input(n - 1) };
    let mut total: u32 = 0;
    let mut count: u32 = 0;
    for i in 0..n - 1 {
        let id = unsafe { host::input(i) };
        let value = {
            let f = File::open(id);
            f.read()
        }; // file closed here
        if total + value <= limit {
            total += value;
            count += 1;
            unsafe { host::output(total) };
        } else {
            break;
        }
    }
    unsafe { host::output(count) };
}
