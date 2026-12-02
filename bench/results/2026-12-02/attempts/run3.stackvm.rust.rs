fn main() {
    let n = host::input_len();
    let l_raw = if n > 0 { host::input(0) } else { 0 };
    let l = l_raw as usize;
    let mut prog = [0u32; 256];
    let mut i = 0usize;
    while i < l && i < 256 {
        let idx = (i as u32) + 1;
        prog[i] = if idx < n { host::input(idx) } else { 0 };
        i += 1;
    }
    let data_start: u32 = l_raw.saturating_add(1);
    let mut data_pos: u32 = data_start;

    let mut stack = [0u32; 16];
    let mut sp: usize = 0;
    let mut cstack = [0u32; 8];
    let mut csp: usize = 0;
    let mut mem = [0u32; 16];
    let mut pc: u32 = 0;
    let mut steps: u32 = 0;
    let mut outs: u32 = 0;

    // returns (code, pc, steps)
    let (code, epc, esteps): (u32, u32, u32);
    loop {
        // 1. pc range
        if (pc as u64) >= (l as u64) {
            code = 5;
            epc = pc;
            esteps = steps;
            break;
        }
        // 2. step limit
        if steps >= 1000 {
            code = 9;
            epc = pc;
            esteps = steps;
            break;
        }
        let op = prog[pc as usize];
        // 3. opcode
        if op > 30 {
            code = 6;
            epc = pc;
            esteps = steps;
            break;
        }
        let has_operand = matches!(op, 1 | 12 | 13 | 14 | 15 | 16 | 17 | 28);
        // 4. operand exists
        let mut operand: u32 = 0;
        if has_operand {
            if (pc as u64) + 1 > (l as u64) - 1 {
                code = 5;
                epc = pc;
                esteps = steps;
                break;
            }
            operand = prog[pc as usize + 1];
        }
        // 5. underflow
        let need: u64 = match op {
            2 | 8 | 13 | 14 | 16 | 19 | 29 => 1,
            3 | 4 | 5 | 6 | 7 | 9 | 10 | 21 | 22 | 23 | 24 | 25 | 26 | 27 | 30 => 2,
            11 => 3,
            28 => (operand as u64) + 1,
            _ => 0,
        };
        if (sp as u64) < need {
            code = 1;
            epc = pc;
            esteps = steps;
            break;
        }
        // 6. overflow
        let grows = matches!(op, 1 | 8 | 10 | 15 | 20 | 28);
        if grows && sp >= 16 {
            code = 2;
            epc = pc;
            esteps = steps;
            break;
        }
        // 7. own errors and execution
        let next = pc.wrapping_add(if has_operand { 2 } else { 1 });
        let mut err: u32 = 0;
        let mut halted = false;
        match op {
            0 => {
                halted = true;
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
                let r = match op {
                    3 => a.wrapping_add(b),
                    4 => a.wrapping_sub(b),
                    5 => a.wrapping_mul(b),
                    6 => {
                        if b == 0 {
                            err = 3;
                            0
                        } else {
                            a / b
                        }
                    }
                    7 => {
                        if b == 0 {
                            err = 3;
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
                if err == 0 {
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
                } else {
                    stack[sp] = mem[operand as usize];
                    sp += 1;
                    pc = next;
                }
            }
            16 => {
                if operand > 15 {
                    err = 4;
                } else {
                    sp -= 1;
                    mem[operand as usize] = stack[sp];
                    pc = next;
                }
            }
            17 => {
                if csp >= 8 {
                    err = 7;
                } else {
                    cstack[csp] = next;
                    csp += 1;
                    pc = operand;
                }
            }
            18 => {
                if csp == 0 {
                    err = 8;
                } else {
                    csp -= 1;
                    pc = cstack[csp];
                }
            }
            19 => {
                if outs >= 64 {
                    err = 11;
                } else {
                    sp -= 1;
                    host::output(stack[sp]);
                    outs += 1;
                    pc = next;
                }
            }
            20 => {
                if data_pos >= n || data_pos < data_start {
                    err = 10;
                } else {
                    stack[sp] = host::input(data_pos);
                    data_pos += 1;
                    sp += 1;
                    pc = next;
                }
            }
            28 => {
                let k = operand as usize;
                stack[sp] = stack[sp - 1 - k];
                sp += 1;
                pc = next;
            }
            29 => {
                let a = stack[sp - 1];
                if a > 15 {
                    err = 4;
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
                    err = 4;
                } else {
                    mem[a as usize] = v;
                    sp -= 2;
                    pc = next;
                }
            }
        }
        if err != 0 {
            code = err;
            epc = pc;
            esteps = steps;
            break;
        }
        steps += 1;
        if halted {
            code = 0;
            epc = sp as u32;
            esteps = steps;
            break;
        }
    }
    host::output(code);
    host::output(epc);
    host::output(esteps);
}
