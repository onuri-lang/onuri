import host


def merge(a, b, out):
    i = j = k = 0
    while i < len(a) and j < len(b):
        if a[i] <= b[j]:
            out[k] = a[i]
            i += 1
        else:
            out[k] = b[j]
            j += 1
        k += 1
    while i < len(a):
        out[k] = a[i]
        i += 1
        k += 1
    while j < len(b):
        out[k] = b[j]
        j += 1
        k += 1


def main():
    n = host.input_len()
    pos = 0

    def nxt():
        nonlocal pos
        if pos >= n:
            return 0
        v = host.input(pos)
        pos += 1
        return v

    na = nxt()
    a = [nxt() for _ in range(na)]
    nb = nxt()
    b = [nxt() for _ in range(nb)]
    out = [0] * (na + nb)
    merge(a, b, out)
    for v in out:
        host.output(v)


main()
