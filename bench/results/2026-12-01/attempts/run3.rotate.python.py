def reverse(a, lo, hi):
    # reverse a[lo:hi] in place
    hi -= 1
    while lo < hi:
        a[lo], a[hi] = a[hi], a[lo]
        lo += 1
        hi -= 1


def main():
    n = host.input_len()
    k = host.input(0)
    a = [host.input(i) for i in range(1, n)]
    m = len(a)
    reverse(a, 0, k)
    reverse(a, k, m)
    reverse(a, 0, m)
    for v in a:
        host.output(v)


main()
