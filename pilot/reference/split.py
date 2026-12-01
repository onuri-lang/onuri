def add_into(a, dst, src, n):
    for i in range(n):
        a[dst + i] += a[src + i]


def main():
    n = host.input_len()
    a = [host.input(i) for i in range(n)]
    add_into(a, 0, n // 2, n // 2)
    for x in a:
        host.output(x)


main()
