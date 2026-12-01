struct File(i32);

impl Drop for File {
    fn drop(&mut self) {
        host::file_close(self.0);
    }
}

fn main() {
    let n = host::input_len();
    if n == 0 {
        host::output(0);
        return;
    }
    let limit = host::input(n - 1);
    let mut total: u32 = 0;
    let mut count: u32 = 0;
    for i in 0..n - 1 {
        let v = {
            let f = File(host::file_open(host::input(i)));
            host::file_read(f.0)
        }; // file closed here, before any output
        if total + v > limit {
            break;
        }
        total += v;
        count += 1;
        host::output(total);
    }
    host::output(count);
}
