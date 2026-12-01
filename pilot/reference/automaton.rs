fn step(c: &mut [u32], rule: u32) {
    let old = c.to_vec();
    for i in 0..c.len() {
        let left = if i > 0 { old[i - 1] } else { 0 };
        let right = old.get(i + 1).copied().unwrap_or(0);
        c[i] = (rule >> (4 * left + 2 * old[i] + right)) & 1;
    }
}

fn main() {
    let (rule, steps) = (host::input(0), host::input(1));
    let mut c: Vec<u32> = (2..host::input_len()).map(host::input).collect();
    for _ in 0..steps {
        step(&mut c, rule);
    }
    for &x in &c {
        host::output(x);
    }
    host::output(c.iter().sum());
}
