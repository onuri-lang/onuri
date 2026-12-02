import host

M = 0xFFFFFFFF

OPERAND = {1, 12, 13, 14, 15, 16, 17, 28}
NEED = {
    2: 1, 8: 1, 13: 1, 14: 1, 16: 1, 19: 1, 29: 1,
    3: 2, 4: 2, 5: 2, 6: 2, 7: 2, 9: 2, 10: 2, 21: 2, 22: 2,
    23: 2, 24: 2, 25: 2, 26: 2, 27: 2, 30: 2,
    11: 3,
}
GROW = {1, 8, 10, 15, 20, 28}


def main():
    n = host.input_len()
    vals = [host.input(i) for i in range(n)]
    L = vals[0] if n > 0 else 0
    prog = vals[1:1 + L]
    L = len(prog) if len(prog) < L else L
    data = vals[1 + L:]
    dp = 0
    stack = []
    calls = []
    mem = [0] * 16
    pc = 0
    executed = 0
    outcount = 0
    err = 0

    while True:
        if pc < 0 or pc > L - 1:
            err = 5
            break
        if executed >= 1000:
            err = 9
            break
        op = prog[pc]
        if op > 30:
            err = 6
            break
        x = 0
        if op in OPERAND:
            if pc + 1 > L - 1:
                err = 5
                break
            x = prog[pc + 1]
        need = NEED.get(op, 0)
        if op == 28:
            need = x + 1
        if len(stack) < need:
            err = 1
            break
        if op in GROW and len(stack) >= 16:
            err = 2
            break
        npc = pc + (2 if op in OPERAND else 1)

        if op == 0:
            executed += 1
            break
        elif op == 1:
            stack.append(x)
        elif op == 2:
            stack.pop()
        elif op in (3, 4, 5, 6, 7, 21, 22, 23, 24, 25, 26, 27):
            b = stack[-1]
            a = stack[-2]
            if op in (6, 7) and b == 0:
                err = 3
                break
            if op == 3:
                r = (a + b) & M
            elif op == 4:
                r = (a - b) & M
            elif op == 5:
                r = (a * b) & M
            elif op == 6:
                r = a // b
            elif op == 7:
                r = a % b
            elif op == 21:
                r = 1 if a < b else 0
            elif op == 22:
                r = 1 if a == b else 0
            elif op == 23:
                r = a & b
            elif op == 24:
                r = a | b
            elif op == 25:
                r = a ^ b
            elif op == 26:
                r = 0 if b >= 32 else (a << b) & M
            else:
                r = 0 if b >= 32 else a >> b
            stack.pop()
            stack.pop()
            stack.append(r)
        elif op == 8:
            stack.append(stack[-1])
        elif op == 9:
            stack[-1], stack[-2] = stack[-2], stack[-1]
        elif op == 10:
            stack.append(stack[-2])
        elif op == 11:
            a = stack.pop(-3)
            stack.append(a)
        elif op == 12:
            npc = x
        elif op == 13:
            v = stack.pop()
            if v == 0:
                npc = x
        elif op == 14:
            v = stack.pop()
            if v != 0:
                npc = x
        elif op == 15:
            if x > 15:
                err = 4
                break
            stack.append(mem[x])
        elif op == 16:
            if x > 15:
                err = 4
                break
            mem[x] = stack.pop()
        elif op == 17:
            if len(calls) >= 8:
                err = 7
                break
            calls.append(pc + 2)
            npc = x
        elif op == 18:
            if not calls:
                err = 8
                break
            npc = calls.pop()
        elif op == 19:
            if outcount >= 64:
                err = 11
                break
            v = stack.pop()
            host.output(v)
            outcount += 1
        elif op == 20:
            if dp >= len(data):
                err = 10
                break
            stack.append(data[dp])
            dp += 1
        elif op == 28:
            stack.append(stack[-1 - x])
        elif op == 29:
            a = stack[-1]
            if a > 15:
                err = 4
                break
            stack[-1] = mem[a]
        elif op == 30:
            a = stack[-1]
            if a > 15:
                err = 4
                break
            v = stack[-2]
            stack.pop()
            stack.pop()
            mem[a] = v
        executed += 1
        pc = npc

    if err == 0:
        host.output(0)
        host.output(len(stack))
        host.output(executed)
    else:
        host.output(err)
        host.output(pc)
        host.output(executed)


main()
