fn step(rule: u32, cells: &mut [u32; 32], n: usize) {
    let mut next = [0u32; 32];
    for i in 0..n {
        let left = if i > 0 { cells[i - 1] } else { 0 };
        let right = if i + 1 < n { cells[i + 1] } else { 0 };
        let k = 4 * left + 2 * cells[i] + right;
        next[i] = (rule >> k) & 1;
    }
    *cells = next;
}

fn main() {
    let len = host::input_len();
    if len < 2 {
        return;
    }
    let rule = host::input(0) & 255;
    let steps = host::input(1);
    let n = ((len - 2) as usize).min(32);
    let mut cells = [0u32; 32];
    for i in 0..n {
        cells[i] = host::input(2 + i as u32) & 1;
    }
    for _ in 0..steps {
        step(rule, &mut cells, n);
    }
    let mut count = 0;
    for i in 0..n {
        host::output(cells[i]);
        count += cells[i];
    }
    host::output(count);
}
