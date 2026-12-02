fn rd(i: u32, n: u32) -> u32 {
    if i < n {
        host::input(i)
    } else {
        0
    }
}

fn main() {
    let n = host::input_len();
    if n == 0 {
        return;
    }
    let l_raw = host::input(0);
    let l = if l_raw > 200 { 200 } else { l_raw } as usize;
    let mut prog = [0u32; 200];
    for i in 0..l {
        prog[i] = rd(1 + i as u32, n);
    }
    let data_start: u32 = 1 + l as u32;
    let data_count: u32 = if n > data_start { n - data_start } else { 0 };
    let mut data_pos: u32 = 0;

    let mut stack = [0u32; 16];
    let mut sp: usize = 0;
    let mut calls = [0u32; 8];
    let mut csp: usize = 0;
    let mut mem = [0u32; 16];
    let mut pc: u32 = 0;
    let mut steps: u32 = 0;
    let mut outs: u32 = 0;

    let err: u32;
    loop {
        if (pc as usize) >= l {
            err = 5;
            break;
        }
        if steps >= 1000 {
            err = 9;
            break;
        }
        let op = prog[pc as usize];
        if op > 30 {
            err = 6;
            break;
        }
        let has_operand = matches!(op, 1 | 12 | 13 | 14 | 15 | 16 | 17 | 28);
        let mut operand: u32 = 0;
        if has_operand {
            if (pc as usize) + 1 >= l {
                err = 5;
                break;
            }
            operand = prog[pc as usize + 1];
        }
        let need: u64 = match op {
            2 | 8 | 13 | 14 | 16 | 19 | 29 => 1,
            3 | 4 | 5 | 6 | 7 | 9 | 10 | 21 | 22 | 23 | 24 | 25 | 26 | 27 | 30 => 2,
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
        match op {
            0 => {
                steps += 1;
                err = 0;
                break;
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
            3 | 4 | 5 | 6 | 7 | 21 | 22 | 23 | 24 | 25 | 26 | 27 => {
                let b = stack[sp - 1];
                let a = stack[sp - 2];
                if (op == 6 || op == 7) && b == 0 {
                    err = 3;
                    break;
                }
                let r = match op {
                    3 => a.wrapping_add(b),
                    4 => a.wrapping_sub(b),
                    5 => a.wrapping_mul(b),
                    6 => a / b,
                    7 => a % b,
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
                sp -= 2;
                stack[sp] = r;
                sp += 1;
                pc = next;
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
                pc = operand;
            }
            13 => {
                sp -= 1;
                if stack[sp] == 0 {
                    pc = operand;
                } else {
                    pc = next;
                }
            }
            14 => {
                sp -= 1;
                if stack[sp] != 0 {
                    pc = operand;
                } else {
                    pc = next;
                }
            }
            15 => {
                if operand > 15 {
                    err = 4;
                    break;
                }
                stack[sp] = mem[operand as usize];
                sp += 1;
                pc = next;
            }
            16 => {
                if operand > 15 {
                    err = 4;
                    break;
                }
                sp -= 1;
                mem[operand as usize] = stack[sp];
                pc = next;
            }
            17 => {
                if csp >= 8 {
                    err = 7;
                    break;
                }
                calls[csp] = pc.wrapping_add(2);
                csp += 1;
                pc = operand;
            }
            18 => {
                if csp == 0 {
                    err = 8;
                    break;
                }
                csp -= 1;
                pc = calls[csp];
            }
            19 => {
                if outs >= 64 {
                    err = 11;
                    break;
                }
                sp -= 1;
                host::output(stack[sp]);
                outs += 1;
                pc = next;
            }
            20 => {
                if data_pos >= data_count {
                    err = 10;
                    break;
                }
                stack[sp] = host::input(data_start + data_pos);
                data_pos += 1;
                sp += 1;
                pc = next;
            }
            28 => {
                stack[sp] = stack[sp - 1 - operand as usize];
                sp += 1;
                pc = next;
            }
            29 => {
                let a = stack[sp - 1];
                if a > 15 {
                    err = 4;
                    break;
                }
                stack[sp - 1] = mem[a as usize];
                pc = next;
            }
            _ => {
                // 30 STOREI
                let a = stack[sp - 1];
                if a > 15 {
                    err = 4;
                    break;
                }
                let v = stack[sp - 2];
                mem[a as usize] = v;
                sp -= 2;
                pc = next;
            }
        }
        steps += 1;
    }

    if err == 0 {
        host::output(0);
        host::output(sp as u32);
        host::output(steps);
    } else {
        host::output(err);
        host::output(pc);
        host::output(steps);
    }
}
