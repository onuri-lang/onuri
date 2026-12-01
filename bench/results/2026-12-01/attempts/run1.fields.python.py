import host


def field(rec, k):
    """Return (start, end) indices of field k in rec, or None if there is no field k."""
    start = 0
    idx = 0
    for i, v in enumerate(rec):
        if v == 0:
            if idx == k:
                return start, i
            idx += 1
            start = i + 1
    if idx == k:
        return start, len(rec)
    return None


def main():
    total = host.input_len()
    n = total - 1
    rec = [host.input(i) for i in range(n)]
    k = host.input(n)
    r = field(rec, k)
    if r is None:
        host.output(0)
        host.output(0)
        return
    s, e = r
    acc = 0
    for i in range(s, e):
        acc += rec[i]
    host.output(e - s)
    host.output(acc)


main()
