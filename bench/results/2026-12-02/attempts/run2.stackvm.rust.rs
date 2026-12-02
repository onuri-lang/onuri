#[allow(unused_unsafe)]
fn rd(i: u32, n: u32) -> u32 {
    if i < n {
        unsafe { host::input(i) }
    } else {
        0
    }
}

#[allow(unused_unsafe)]
fn out(v: u32) {
    unsafe { host::output(v) }
}

#[allow(unused_unsafe)]
fn main() {
    let n: u32 = unsafe { host::input_len() };
    if n == 0 {
        return;
    }
    let l_raw = rd(0, n);
    let l = if l_raw > 200 { 200 } else { l_raw } as usize;
    let mut prog = [0u32; 200];
    for i in 0..l {
        prog[i] = rd(1 + i as u32, n);
    }
    let data_start: u32 = 1 + l_raw;
    let data_end: u32 = n;
    let mut data_pos: u32 = data_start;

    let mut stack = [0u32; 16];
    let mut sp: usize = 0;
    let mut cstack = [0usize; 8];
    let mut csp: usize = 0;
    let mut mem = [0u32; 16];
    let mut pc: usize = 0;
    let mut steps: u32 = 0;
    let mut outs: u32 = 0;

    let err: u32;
    loop {
        if pc >= l {
            err = 5;
            break;
        }
        if steps >= 1000 {
            err = 9;
            break;
        }
        let op = prog[pc];
        if op > 30 {
            err = 6;
            break;
        }
        let has_operand = matches!(op, 1 | 12 | 13 | 14 | 15 | 16 | 17 | 28);
        let mut operand: u32 = 0;
        if has_operand {
            if pc + 1 > l - 1 {
                err = 5;
                break;
            }
            operand = prog[pc + 1];
        }
        let need: u64 = match op {
            2 | 8 | 13 | 14 | 16 | 19 | 29 => 1,
            3..=7 | 9 | 10 | 21..=27 | 30 => 2,
            11 => 3,
            28 => operand as u64 + 1,
            _ => 0,
        };
        if (sp as u64) < need {
            err = 1;
            break;
        }
        let grows = matches!(op, 1 | 8 | 10 | 15 | 20 | 28);
        if grows && sp >= 16 {
            err = 2;
            break;
        }
        let next = pc + if has_operand { 2 } else { 1 };
        let mut e: u32 = 0;
        match op {
            0 => {
                steps += 1;
                out_final_halt(sp as u32, steps);
                return;
            }
            1 => {
                stack[sp] = operand;
                sp += 1;
                pc = next;
            }
            2 => {
                sp -= 1;
                pc = next;
            }
            3..=7 | 21..=27 => {
                let b = stack[sp - 1];
                let a = stack[sp - 2];
                let r = match op {
                    3 => a.wrapping_add(b),
                    4 => a.wrapping_sub(b),
                    5 => a.wrapping_mul(b),
                    6 => {
                        if b == 0 {
                            e = 3;
                            0
                        } else {
                            a / b
                        }
                    }
                    7 => {
                        if b == 0 {
                            e = 3;
                            0
                        } else {
                            a % b
                        }
                    }
                    21 => (a < b) as u32,
                    22 => (a == b) as u32,
                    23 => a & b,
                    24 => a | b,
                    25 => a ^ b,
                    26 => {
                        if b >= 32 {
                            0
                        } else {
                            a << b
                        }
                    }
                    _ => {
                        if b >= 32 {
                            0
                        } else {
                            a >> b
                        }
                    }
                };
                if e == 0 {
                    sp -= 2;
                    stack[sp] = r;
                    sp += 1;
                    pc = next;
                }
            }
            8 => {
                stack[sp] = stack[sp - 1];
                sp += 1;
                pc = next;
            }
            9 => {
                stack.swap(sp - 1, sp - 2);
                pc = next;
            }
            10 => {
                stack[sp] = stack[sp - 2];
                sp += 1;
                pc = next;
            }
            11 => {
                let a = stack[sp - 3];
                let b = stack[sp - 2];
                let c = stack[sp - 1];
                stack[sp - 3] = b;
                stack[sp - 2] = c;
                stack[sp - 1] = a;
                pc = next;
            }
            12 => {
                pc = operand as usize;
            }
            13 => {
                let v = stack[sp - 1];
                sp -= 1;
                pc = if v == 0 { operand as usize } else { next };
            }
            14 => {
                let v = stack[sp - 1];
                sp -= 1;
                pc = if v != 0 { operand as usize } else { next };
            }
            15 => {
                if operand > 15 {
                    e = 4;
                } else {
                    stack[sp] = mem[operand as usize];
                    sp += 1;
                    pc = next;
                }
            }
            16 => {
                if operand > 15 {
                    e = 4;
                } else {
                    mem[operand as usize] = stack[sp - 1];
                    sp -= 1;
                    pc = next;
                }
            }
            17 => {
                if csp >= 8 {
                    e = 7;
                } else {
                    cstack[csp] = pc + 2;
                    csp += 1;
                    pc = operand as usize;
                }
            }
            18 => {
                if csp == 0 {
                    e = 8;
                } else {
                    csp -= 1;
                    pc = cstack[csp];
                }
            }
            19 => {
                if outs >= 64 {
                    e = 11;
                } else {
                    let v = stack[sp - 1];
                    sp -= 1;
                    out(v);
                    outs += 1;
                    pc = next;
                }
            }
            20 => {
                if data_pos >= data_end {
                    e = 10;
                } else {
                    stack[sp] = rd(data_pos, n);
                    data_pos += 1;
                    sp += 1;
                    pc = next;
                }
            }
            28 => {
                let idx = sp - 1 - operand as usize;
                stack[sp] = stack[idx];
                sp += 1;
                pc = next;
            }
            29 => {
                let a = stack[sp - 1];
                if a > 15 {
                    e = 4;
                } else {
                    stack[sp - 1] = mem[a as usize];
                    pc = next;
                }
            }
            _ => {
                // 30 STOREI
                let a = stack[sp - 1];
                let v = stack[sp - 2];
                if a > 15 {
                    e = 4;
                } else {
                    mem[a as usize] = v;
                    sp -= 2;
                    pc = next;
                }
            }
        }
        if e != 0 {
            err = e;
            break;
        }
        steps += 1;
    }
    out(err);
    out(pc as u32);
    out(steps);
}

fn out_final_halt(depth: u32, steps: u32) {
    out(0);
    out(depth);
    out(steps);
}
