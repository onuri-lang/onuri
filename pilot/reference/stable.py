def sort(pairs):
    # Insertion sort by key; equal keys keep their order.
    for i in range(1, len(pairs)):
        p = pairs[i]
        j = i
        while j > 0 and pairs[j - 1][0] > p[0]:
            pairs[j] = pairs[j - 1]
            j -= 1
        pairs[j] = p


def main():
    n = host.input(0)
    pairs = [(host.input(1 + 2 * i), host.input(2 + 2 * i)) for i in range(n)]
    sort(pairs)
    for _, v in pairs:
        host.output(v)
    host.output(len({k for k, _ in pairs}))


main()
