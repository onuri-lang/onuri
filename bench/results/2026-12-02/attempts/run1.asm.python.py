import host


def is_name(s):
    if len(s) < 1 or len(s) > 8:
        return False
    if not ('a' <= s[0] <= 'z'):
        return False
    for c in s[1:]:
        if not (('a' <= c <= 'z') or ('0' <= c <= '9')):
            return False
    return True


def is_digits(s):
    if len(s) == 0:
        return False
    for c in s:
        if not ('0' <= c <= '9'):
            return False
    return True


SPECS = {
    'halt': [],
    'nop': [],
    'ldi': ['r', 'i'],
    'add': ['r', 'r', 'r'],
    'sub': ['r', 'r', 'r'],
    'and': ['r', 'r', 'r'],
    'or': ['r', 'r', 'r'],
    'mov': ['r', 'r'],
    'jmp': ['l'],
    'jz': ['r', 'l'],
}


def main():
    n = host.input_len()
    chars = []
    for i in range(n):
        chars.append(chr(host.input(i)))
    src = ''.join(chars)
    lines = src.split('\n')

    # first pass
    parsed = []  # (label_err, instr_part or None, address)
    labels = {}
    addr = 0
    for line in lines:
        k = line.find(';')
        if k >= 0:
            line = line[:k]
        label_err = 0
        k = line.find(':')
        if k >= 0:
            lab = line[:k].strip(' ')
            instr = line[k + 1:].strip(' ')
            if not is_name(lab):
                label_err = 1
            elif lab in labels:
                label_err = 5
            else:
                labels[lab] = addr
        else:
            instr = line.strip(' ')
        if instr == '':
            parsed.append((label_err, None, -1))
        else:
            parsed.append((label_err, instr, addr))
            addr += 1
    count = addr

    words = []
    errors = []
    for idx, (label_err, instr, a) in enumerate(parsed):
        lineno = idx + 1
        err = label_err
        word = 0
        if err == 0 and instr is not None:
            sp = instr.find(' ')
            if sp >= 0:
                mn = instr[:sp]
                rest = instr[sp + 1:]
            else:
                mn = instr
                rest = ''
            if mn not in SPECS:
                err = 1
            else:
                if rest.replace(' ', '') == '':
                    ops = []
                else:
                    ops = [o.strip(' ') for o in rest.split(',')]
                spec = SPECS[mn]
                if len(ops) != len(spec):
                    err = 1
                else:
                    vals = []
                    for kind, op in zip(spec, ops):
                        if kind == 'r':
                            if len(op) == 2 and op[0] == 'r' and '0' <= op[1] <= '7':
                                vals.append(int(op[1]))
                            else:
                                err = 2
                                break
                        elif kind == 'i':
                            if is_digits(op):
                                v = int(op)
                            elif len(op) > 0 and '0' <= op[0] <= '9':
                                err = 1
                                break
                            elif is_name(op):
                                if op not in labels:
                                    err = 4
                                    break
                                v = labels[op]
                            else:
                                err = 1
                                break
                            if v > 255:
                                err = 3
                                break
                            vals.append(v)
                        else:  # label
                            if not is_name(op):
                                err = 1
                                break
                            if op not in labels:
                                err = 4
                                break
                            v = labels[op]
                            if mn == 'jz':
                                off = v - (a + 1)
                                if off < -16 or off > 15:
                                    err = 6
                                    break
                                vals.append(off & 31)
                            else:
                                vals.append(v)
                    if err == 0:
                        if mn == 'halt':
                            word = 0x0000
                        elif mn == 'nop':
                            word = 0x5000
                        elif mn == 'ldi':
                            word = 0x1000 | (vals[0] << 8) | vals[1]
                        elif mn in ('add', 'sub', 'and', 'or'):
                            base = {'add': 0x2000, 'sub': 0x3000, 'and': 0x4000, 'or': 0x5000}[mn]
                            word = base | (vals[0] << 8) | (vals[1] << 4) | vals[2]
                        elif mn == 'mov':
                            word = 0x5000 | (vals[0] << 8) | (vals[1] << 4) | vals[1]
                        elif mn == 'jmp':
                            word = 0x6000 | vals[0]
                        elif mn == 'jz':
                            word = 0x7000 | (vals[0] << 8) | vals[1]
        if err != 0:
            errors.append((lineno, err))
        elif instr is not None:
            words.append(word)

    if not errors:
        for w in words:
            host.output(w)
        host.output(count)
    else:
        host.output(65536)
        for ln, e in errors:
            host.output(ln)
            host.output(e)
        host.output(len(errors))


main()
