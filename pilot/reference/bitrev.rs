fn main() {
    for i in 0..host::input_len() {
        let x = host::input(i);
        host::output(x.count_ones());
        host::output(x.reverse_bits());
        host::output(x.trailing_zeros());
    }
}
