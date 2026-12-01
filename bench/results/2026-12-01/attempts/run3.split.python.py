import host


def add_into(a, dst, src, length):
    for i in range(length):
        a[dst + i] = a[dst + i] + a[src + i]


def main():
    n = host.input_len()
    a = [host.input(i) for i in range(n)]
    half = n // 2
    add_into(a, 0, half, half)
    for v in a:
        host.output(v)


main()
