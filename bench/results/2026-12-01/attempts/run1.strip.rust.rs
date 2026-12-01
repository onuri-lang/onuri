#[derive(Clone, Copy, PartialEq)]
enum State {
    Code,
    Slash,
    Line,
    Block,
    BlockStar,
}

#[allow(unused_unsafe)]
fn main() {
    let n = unsafe { host::input_len() };
    let mut count: u32 = 0;
    let mut state = State::Code;
    let mut emit = |v: u32, count: &mut u32| {
        unsafe { host::output(v) };
        *count += 1;
    };
    for i in 0..n {
        let c = unsafe { host::input(i) };
        state = match state {
            State::Code => {
                if c == 47 {
                    State::Slash
                } else {
                    emit(c, &mut count);
                    State::Code
                }
            }
            State::Slash => {
                if c == 47 {
                    State::Line
                } else if c == 42 {
                    State::Block
                } else {
                    emit(47, &mut count);
                    emit(c, &mut count);
                    State::Code
                }
            }
            State::Line => {
                if c == 10 {
                    emit(c, &mut count);
                    State::Code
                } else {
                    State::Line
                }
            }
            State::Block => {
                if c == 42 {
                    State::BlockStar
                } else {
                    State::Block
                }
            }
            State::BlockStar => {
                if c == 47 {
                    State::Code
                } else if c == 42 {
                    State::BlockStar
                } else {
                    State::Block
                }
            }
        };
    }
    if state == State::Slash {
        emit(47, &mut count);
    }
    unsafe { host::output(count) };
}
