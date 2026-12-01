def reverse(a, lo, hi):
    hi -= 1
    while lo < hi:
        a[lo], a[hi] = a[hi], a[lo]
        lo += 1
        hi -= 1


def main():
    k = host.input(0)
    a = [host.input(i) for i in range(1, host.input_len())]
    reverse(a, 0, k)
    reverse(a, k, len(a))
    reverse(a, 0, len(a))
    for x in a:
        host.output(x)


main()
