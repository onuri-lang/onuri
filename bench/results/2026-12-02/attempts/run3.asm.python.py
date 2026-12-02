import host

LOW = "abcdefghijklmnopqrstuvwxyz"
DIG = "0123456789"


def is_name(s):
    if len(s) < 1 or len(s) > 8:
        return False
    if s[0] not in LOW:
        return False
    for c in s[1:]:
        if c not in LOW and c not in DIG:
            return False
    return True


def is_digits(s):
    if len(s) == 0:
        return False
    for c in s:
        if c not in DIG:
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

    parsed = []  # (label or None, instr)
    labels = {}
    addr = 0
    for line in raw_lines:
        p = line.find(";")
        if p >= 0:
            line = line[:p]
        c = line.find(":")
        if c >= 0:
            lab = line[:c].strip(" ")
            ins = line[c + 1:].strip(" ")
        else:
            lab = None
            ins = line.strip(" ")
        if lab is not None and is_name(lab) and lab not in labels:
            labels[lab] = addr
        parsed.append((lab, ins, addr if ins != "" else None))
        if ins != "":
            addr += 1
    total = addr

    errors = []
    words = []
    seen = set()
    for idx, (lab, ins, a) in enumerate(parsed):
        lineno = idx + 1
        err = 0
        if lab is not None:
            if not is_name(lab):
                err = 1
            elif lab in seen:
                err = 5
            else:
                seen.add(lab)
        if ins == "":
            if err:
                errors.append((lineno, err))
            continue
        word = 0
        if err == 0:
            sp = ins.find(" ")
            if sp >= 0:
                mn = ins[:sp]
                rest = ins[sp + 1:]
            else:
                mn = ins
                rest = ""
            if mn not in SPECS:
                err = 1
            else:
                if rest.replace(" ", "") == "":
                    ops = []
                else:
                    ops = [o.strip(" ") for o in rest.split(",")]
                spec = SPECS[mn]
                if len(ops) != len(spec):
                    err = 1
                else:
                    vals = []
                    for kind, o in zip(spec, ops):
                        if kind == "r":
                            if len(o) == 2 and o[0] == "r" and o[1] in "01234567":
                                vals.append(int(o[1]))
                            else:
                                err = 2
                                break
                        elif kind == "i":
                            if len(o) > 0 and o[0] in DIG:
                                if not is_digits(o):
                                    err = 1
                                    break
                                v = int(o)
                            elif is_name(o):
                                if o not in labels:
                                    err = 4
                                    break
                                v = labels[o]
                            else:
                                err = 1
                                break
                            if v > 255:
                                err = 3
                                break
                            vals.append(v)
                        else:
                            if not is_name(o):
                                err = 1
                                break
                            if o not in labels:
                                err = 4
                                break
                            v = labels[o]
                            if mn == "jz":
                                off = v - (a + 1)
                                if off < -16 or off > 15:
                                    err = 6
                                    break
                                vals.append(off & 31)
                            else:
                                vals.append(v)
                    if err == 0:
                        if mn == "halt":
                            word = 0x0000
                        elif mn == "nop":
                            word = 0x5000
                        elif mn == "ldi":
                            word = 0x1000 | (vals[0] << 8) | vals[1]
                        elif mn in ("add", "sub", "and", "or"):
                            base = {"add": 0x2000, "sub": 0x3000, "and": 0x4000, "or": 0x5000}[mn]
                            word = base | (vals[0] << 8) | (vals[1] << 4) | vals[2]
                        elif mn == "mov":
                            word = 0x5000 | (vals[0] << 8) | (vals[1] << 4) | vals[1]
                        elif mn == "jmp":
                            word = 0x6000 | vals[0]
                        elif mn == "jz":
                            word = 0x7000 | (vals[0] << 8) | vals[1]
        if err:
            errors.append((lineno, err))
        words.append(word)

    if not errors:
        for w in words:
            host.output(w)
        host.output(total)
    else:
        host.output(65536)
        for ln, e in errors:
            host.output(ln)
            host.output(e)
        host.output(len(errors))


main()
