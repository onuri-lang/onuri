ALU = {"add": 2, "sub": 3, "and": 4, "or": 5}
OPERANDS = {"halt": 0, "nop": 0, "jmp": 1, "ldi": 2, "mov": 2, "jz": 2,
            "add": 3, "sub": 3, "and": 3, "or": 3}


class AsmError(Exception):
    def __init__(self, code):
        self.code = code


def is_name(s):
    if not 1 <= len(s) <= 8 or not "a" <= s[0] <= "z":
        return False
    return all("a" <= c <= "z" or "0" <= c <= "9" for c in s)


def split_line(line):
    """(label or None, instruction part) of a line, without its comment."""
    line = line.split(";", 1)[0]
    if ":" in line:
        label, rest = line.split(":", 1)
        return label.strip(" "), rest.strip(" ")
    return None, line.strip(" ")


def register(s):
    if len(s) == 2 and s[0] == "r" and "0" <= s[1] <= "7":
        return ord(s[1]) - 48
    raise AsmError(2)


def label_value(s, labels):
    if not is_name(s):
        raise AsmError(1)
    if s not in labels:
        raise AsmError(4)
    return labels[s]


def immediate(s, labels):
    if s[:1].isdigit():
        if not all("0" <= c <= "9" for c in s):
            raise AsmError(1)
        v = int(s)
    else:
        v = label_value(s, labels)
    if v > 255:
        raise AsmError(3)
    return v


def encode(instr, addr, labels):
    if " " in instr:
        mnemonic, rest = instr.split(" ", 1)
        rest = rest.strip(" ")
    else:
        mnemonic, rest = instr, ""
    ops = [op.strip(" ") for op in rest.split(",")] if rest else []
    if mnemonic not in OPERANDS or len(ops) != OPERANDS[mnemonic]:
        raise AsmError(1)
    if mnemonic == "halt":
        return 0
    if mnemonic == "nop":
        return 0x5000
    if mnemonic == "ldi":
        d = register(ops[0])
        return 0x1000 | d << 8 | immediate(ops[1], labels)
    if mnemonic == "mov":
        d = register(ops[0])
        a = register(ops[1])
        return 0x5000 | d << 8 | a << 4 | a
    if mnemonic == "jmp":
        return 0x6000 | label_value(ops[0], labels)
    if mnemonic == "jz":
        a = register(ops[0])
        offset = label_value(ops[1], labels) - (addr + 1)
        if not -16 <= offset <= 15:
            raise AsmError(6)
        return 0x7000 | a << 8 | (offset & 31)
    d = register(ops[0])
    a = register(ops[1])
    b = register(ops[2])
    return ALU[mnemonic] << 12 | d << 8 | a << 4 | b


def main():
    text = "".join(chr(host.input(i)) for i in range(host.input_len()))
    lines = text.split("\n")
    labels = {}
    label_errors = [0] * len(lines)
    addr = 0
    for i, line in enumerate(lines):
        label, instr = split_line(line)
        if label is not None:
            if not is_name(label):
                label_errors[i] = 1
            elif label in labels:
                label_errors[i] = 5
            else:
                labels[label] = addr
        if instr:
            addr += 1
    words = []
    errors = []
    addr = 0
    for i, line in enumerate(lines):
        _, instr = split_line(line)
        err = label_errors[i]
        if instr:
            try:
                words.append(encode(instr, addr, labels))
            except AsmError as e:
                if err == 0:
                    err = e.code
            addr += 1
        if err:
            errors.append((i + 1, err))
    if errors:
        host.output(65536)
        for line_no, code in errors:
            host.output(line_no)
            host.output(code)
        host.output(len(errors))
    else:
        for w in words:
            host.output(w)
        host.output(len(words))


main()
