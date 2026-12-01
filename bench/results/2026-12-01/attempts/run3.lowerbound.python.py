import host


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
    total = host.input_len()
    if total == 0:
        return
    n = host.input(0)
    a = [host.input(1 + i) for i in range(n)]
    for i in range(1 + n, total):
        q = host.input(i)
        first = lower_bound(a, q)
        host.output(first)
        host.output(lower_bound(a, q + 1) - first)


main()
