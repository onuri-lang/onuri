enum State {
    Code,
    Line,
    Block,
}

fn main() {
    let src: Vec<u32> = (0..host::input_len()).map(host::input).collect();
    let at = |i: usize| src.get(i).copied().unwrap_or(0);
    let (mut state, mut kept, mut i) = (State::Code, 0, 0);
    while i < src.len() {
        let c = at(i);
        match state {
            State::Code if c == b'/' as u32 && at(i + 1) == b'/' as u32 => {
                state = State::Line;
                i += 2;
            }
            State::Code if c == b'/' as u32 && at(i + 1) == b'*' as u32 => {
                state = State::Block;
                i += 2;
            }
            State::Code => {
                host::output(c);
                kept += 1;
                i += 1;
            }
            State::Line if c == b'\n' as u32 => state = State::Code,
            State::Block if c == b'*' as u32 && at(i + 1) == b'/' as u32 => {
                state = State::Code;
                i += 2;
            }
            State::Line | State::Block => i += 1,
        }
    }
    host::output(kept);
}
