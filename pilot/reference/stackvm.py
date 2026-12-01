MASK = 0xFFFFFFFF
STACK, CALLS, MAX_STEPS, MAX_OUT = 16, 8, 1000, 64

UNDERFLOW, OVERFLOW, DIV_ZERO, BAD_ADDR, PC_RANGE = 1, 2, 3, 4, 5
BAD_OP, CALL_OVERFLOW, EMPTY_RETURN, STEP_LIMIT, NO_INPUT, OUT_LIMIT = 6, 7, 8, 9, 10, 11

WITH_OPERAND = {1, 12, 13, 14, 15, 16, 17, 28}
GROWS = {1, 8, 10, 15, 20, 28}


class Fault(Exception):
    def __init__(self, code):
        super().__init__(code)
        self.code = code


def needs(op, arg):
    if op in (2, 8, 13, 14, 16, 19, 29):
        return 1
    if 3 <= op <= 7 or op in (9, 10, 30) or 21 <= op <= 27:
        return 2
    if op == 11:
        return 3
    if op == 28:
        return arg + 1
    return 0


def binary(op, a, b):
    if op == 3:
        return (a + b) & MASK
    if op == 4:
        return (a - b) & MASK
    if op == 5:
        return (a * b) & MASK
    if op == 6:
        return a // b
    if op == 7:
        return a % b
    if op == 21:
        return int(a < b)
    if op == 22:
        return int(a == b)
    if op == 23:
        return a & b
    if op == 24:
        return a | b
    if op == 25:
        return a ^ b
    if op == 26:
        return (a << b) & MASK if b < 32 else 0
    return a >> b if b < 32 else 0


class Vm:
    def __init__(self, code, data):
        self.code, self.data = code, data
        self.stack, self.calls = [], []
        self.mem = [0] * 16
        self.pc = self.steps = self.next_in = self.outs = 0

    def check(self):
        if self.pc >= len(self.code):
            raise Fault(PC_RANGE)
        if self.steps == MAX_STEPS:
            raise Fault(STEP_LIMIT)
        op = self.code[self.pc]
        if op > 30:
            raise Fault(BAD_OP)
        arg = 0
        if op in WITH_OPERAND:
            if self.pc + 1 >= len(self.code):
                raise Fault(PC_RANGE)
            arg = self.code[self.pc + 1]
        if len(self.stack) < needs(op, arg):
            raise Fault(UNDERFLOW)
        if op in GROWS and len(self.stack) == STACK:
            raise Fault(OVERFLOW)
        top = self.stack[-1] if self.stack else 0
        if op in (6, 7) and top == 0:
            raise Fault(DIV_ZERO)
        if (op in (15, 16) and arg >= 16) or (op in (29, 30) and top >= 16):
            raise Fault(BAD_ADDR)
        if op == 17 and len(self.calls) == CALLS:
            raise Fault(CALL_OVERFLOW)
        if op == 18 and not self.calls:
            raise Fault(EMPTY_RETURN)
        if op == 20 and self.next_in == len(self.data):
            raise Fault(NO_INPUT)
        if op == 19 and self.outs == MAX_OUT:
            raise Fault(OUT_LIMIT)
        return op, arg

    def step(self):
        """Runs one instruction; True when the machine halted."""
        op, arg = self.check()
        self.steps += 1
        nxt = self.pc + (2 if op in WITH_OPERAND else 1)
        st = self.stack
        if op == 0:
            return True
        elif op == 1:
            st.append(arg)
        elif op == 2:
            st.pop()
        elif 3 <= op <= 7 or 21 <= op <= 27:
            b = st.pop()
            a = st.pop()
            st.append(binary(op, a, b))
        elif op == 8:
            st.append(st[-1])
        elif op == 9:
            st[-1], st[-2] = st[-2], st[-1]
        elif op == 10:
            st.append(st[-2])
        elif op == 11:
            st.append(st.pop(-3))
        elif op == 12:
            nxt = arg
        elif op in (13, 14):
            v = st.pop()
            if (v == 0) == (op == 13):
                nxt = arg
        elif op == 15:
            st.append(self.mem[arg])
        elif op == 16:
            self.mem[arg] = st.pop()
        elif op == 17:
            self.calls.append(self.pc + 2)
            nxt = arg
        elif op == 18:
            nxt = self.calls.pop()
        elif op == 19:
            host.output(st.pop())
            self.outs += 1
        elif op == 20:
            st.append(self.data[self.next_in])
            self.next_in += 1
        elif op == 28:
            st.append(st[-1 - arg])
        elif op == 29:
            st.append(self.mem[st.pop()])
        else:
            a = st.pop()
            self.mem[a] = st.pop()
        self.pc = nxt
        return False


def main():
    inp = [host.input(i) for i in range(host.input_len())]
    n = inp[0]
    vm = Vm(inp[1:1 + n], inp[1 + n:])
    try:
        while not vm.step():
            pass
        host.output(0)
        host.output(len(vm.stack))
        host.output(vm.steps)
    except Fault as f:
        host.output(f.code)
        host.output(vm.pc)
        host.output(vm.steps)


main()
