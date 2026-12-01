import host


def find_largest(a):
    best = 0
    for i in range(1, len(a)):
        if a[i] > a[best]:
            best = i
    return best


def main():
    n = host.input(0)
    a = [host.input(1 + i) for i in range(n)]
    k = host.input(1 + n)
    # once incremented, the first max stays the strict first max, so k steps = one add of k
    if n > 0 and k > 0:
        a[find_largest(a)] += k
    for v in a:
        host.output(v)


main()
