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
    # After one increment the chosen element is strictly largest, so it wins every later round.
    if n > 0 and k > 0:
        i = find_largest(a)
        a[i] = (a[i] + k) & 0xFFFFFFFF
    for v in a:
        host.output(v)


main()
