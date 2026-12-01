fn step(rule: u32, cells: &mut [u32; 32], n: usize) {
    let old = *cells;
    for i in 0..n {
        let left = if i > 0 { old[i - 1] } else { 0 };
        let right = if i + 1 < n { old[i + 1] } else { 0 };
        let k = 4 * left + 2 * old[i] + right;
        cells[i] = (rule >> k) & 1;
    }
}

fn main() {
    let len = host::input_len();
    let rule = host::input(0);
    let steps = host::input(1);
    let mut cells = [0u32; 32];
    let mut n = 0usize;
    let mut i = 2;
    while i < len && n < 32 {
        cells[n] = host::input(i) & 1;
        n += 1;
        i += 1;
    }
    for _ in 0..steps {
        step(rule, &mut cells, n);
    }
    let mut count = 0;
    for c in cells.iter().take(n) {
        host::output(*c);
        count += *c;
    }
    host::output(count);
}
