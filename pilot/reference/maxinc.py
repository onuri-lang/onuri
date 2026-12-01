def max_index(a):
    m = 0
    for i in range(1, len(a)):
        if a[i] > a[m]:
            m = i
    return m


def main():
    n = host.input(0)
    a = [host.input(1 + i) for i in range(n)]
    for _ in range(host.input(1 + n)):
        a[max_index(a)] += 1
    for v in a:
        host.output(v)


main()
