struct File {
    h: i32,
}

impl Drop for File {
    fn drop(&mut self) {
        host::file_close(self.h);
    }
}

fn main() {
    let n = host::input_len() - 1;
    let limit = host::input(n);
    let (mut total, mut added) = (0, 0);
    for i in 0..n {
        let f = File {
            h: host::file_open(host::input(i)),
        };
        let v = host::file_read(f.h);
        if total + v > limit {
            break;
        }
        drop(f);
        total += v;
        added += 1;
        host::output(total);
    }
    host::output(added);
}
