def lower_bound(a, q):
    lo, hi = 0, len(a)
    while lo < hi:
        mid = (lo + hi) // 2
        if a[mid] < q:
            lo = mid + 1
        else:
            hi = mid
    return lo


def main():
    n = host.input(0)
    a = [host.input(1 + i) for i in range(n)]
    for i in range(1 + n, host.input_len()):
        q = host.input(i)
        first = lower_bound(a, q)
        host.output(first)
        host.output(lower_bound(a, q + 1) - first)


main()
