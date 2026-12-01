def sort(pairs):
    # insertion sort: stable
    for i in range(1, len(pairs)):
        cur = pairs[i]
        j = i - 1
        while j >= 0 and pairs[j][0] > cur[0]:
            pairs[j + 1] = pairs[j]
            j -= 1
        pairs[j + 1] = cur


def main():
    total = host.input_len()
    if total == 0:
        host.output(0)
        return
    n = host.input(0)
    n = min(n, (total - 1) // 2)
    pairs = [(host.input(1 + 2 * i), host.input(2 + 2 * i)) for i in range(n)]
    sort(pairs)
    distinct = 0
    prev = None
    for k, v in pairs:
        host.output(v)
        if k != prev:
            distinct += 1
            prev = k
    host.output(distinct)


main()
