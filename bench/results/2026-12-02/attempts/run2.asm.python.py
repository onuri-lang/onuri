LOWER = "abcdefghijklmnopqrstuvwxyz"
DIGITS = "0123456789"


def is_name(s):
    if len(s) < 1 or len(s) > 8:
        return False
    if s[0] not in LOWER:
        return False
    for c in s[1:]:
        if c not in LOWER and c not in DIGITS:
            return False
    return True


SPECS = {
    "halt": [],
    "nop": [],
    "ldi": ["r", "i"],
    "add": ["r", "r", "r"],
    "sub": ["r", "r", "r"],
    "and": ["r", "r", "r"],
    "or": ["r", "r", "r"],
    "mov": ["r", "r"],
    "jmp": ["l"],
    "jz": ["r", "l"],
}


def main():
    n = host.input_len()
    src = "".join(chr(host.input(i)) for i in range(n))
    raw_lines = src.split("\n")

    parsed = []  # (label or None, instr string)
    for line in raw_lines:
        p = line.find(";")
        if p >= 0:
            line = line[:p]
        q = line.find(":")
        if q >= 0:
            label = line[:q].strip(" ")
            instr = line[q + 1:].strip(" ")
        else:
            label = None
            instr = line.strip(" ")
        parsed.append((label, instr))

    # first pass: labels and addresses
    labels = {}
    addrs = []
    label_err = []
    addr = 0
    for label, instr in parsed:
        err = 0
        if label is not None:
            if not is_name(label):
                err = 1
            elif label in labels:
                err = 5
            else:
                labels[label] = addr
        label_err.append(err)
        if instr != "":
            addrs.append(addr)
            addr += 1
        else:
            addrs.append(-1)
    count = addr

    words = []
    errors = []
    for idx, (label, instr) in enumerate(parsed):
        err = label_err[idx]
        if instr == "":
            if err:
                errors.append((idx + 1, err))
            continue
        word = 0
        if not err:
            err, word = assemble(instr, addrs[idx], labels)
        if err:
            errors.append((idx + 1, err))
        else:
            words.append(word)

    if not errors:
        for w in words:
            host.output(w)
        host.output(count)
    else:
        host.output(65536)
        for ln, code in errors:
            host.output(ln)
            host.output(code)
        host.output(len(errors))


def assemble(instr, address, labels):
    sp = instr.find(" ")
    if sp >= 0:
        mn = instr[:sp]
        rest = instr[sp + 1:]
    else:
        mn = instr
        rest = ""
    if mn not in SPECS:
        return 1, 0
    spec = SPECS[mn]
    if rest.replace(" ", "") == "":
        ops = []
    else:
        ops = [o.strip(" ") for o in rest.split(",")]
    if len(ops) != len(spec):
        return 1, 0
    vals = []
    for kind, op in zip(spec, ops):
        if kind == "r":
            if len(op) == 2 and op[0] == "r" and op[1] in "01234567":
                vals.append(int(op[1]))
            else:
                return 2, 0
        elif kind == "i":
            if op != "" and op[0] in DIGITS:
                for c in op:
                    if c not in DIGITS:
                        return 1, 0
                v = int(op)
            elif is_name(op):
                if op not in labels:
                    return 4, 0
                v = labels[op]
            else:
                return 1, 0
            if v > 255:
                return 3, 0
            vals.append(v)
        else:  # label
            if not is_name(op):
                return 1, 0
            if op not in labels:
                return 4, 0
            v = labels[op]
            if mn == "jz":
                off = v - (address + 1)
                if off < -16 or off > 15:
                    return 6, 0
                vals.append(off & 31)
            else:
                vals.append(v)
    if mn == "halt":
        w = 0x0000
    elif mn == "nop":
        w = 0x5000
    elif mn == "ldi":
        w = 0x1000 | vals[0] << 8 | vals[1]
    elif mn in ("add", "sub", "and", "or"):
        base = {"add": 0x2000, "sub": 0x3000, "and": 0x4000, "or": 0x5000}[mn]
        w = base | vals[0] << 8 | vals[1] << 4 | vals[2]
    elif mn == "mov":
        w = 0x5000 | vals[0] << 8 | vals[1] << 4 | vals[1]
    elif mn == "jmp":
        w = 0x6000 | vals[0]
    else:
        w = 0x7000 | vals[0] << 8 | vals[1]
    return 0, w


main()
