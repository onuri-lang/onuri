fn main() {
    let n = host::input_len();
    if n == 0 {
        return;
    }
    let mut s = host::input(0) as f64;
    let mut max = s;
    host::output(s.floor() as u32);
    for i in 1..n {
        let x = host::input(i) as f64;
        s = s + (x - s) * 0.25;
        if s > max {
            max = s;
        }
        host::output(s.floor() as u32);
    }
    host::output(max.floor() as u32);
}
