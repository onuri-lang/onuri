def field(rec, k):
    """The start and end of field `k` in `rec`, or None."""
    start = 0
    for i in range(len(rec) + 1):
        if i == len(rec) or rec[i] == 0:
            if k == 0:
                return start, i
            k -= 1
            start = i + 1
    return None


def main():
    n = host.input_len() - 1
    rec = [host.input(i) for i in range(n)]
    f = field(rec, host.input(n))
    if f is None:
        host.output(0)
        host.output(0)
    else:
        start, end = f
        host.output(end - start)
        host.output(sum(rec[i] for i in range(start, end)))


main()
