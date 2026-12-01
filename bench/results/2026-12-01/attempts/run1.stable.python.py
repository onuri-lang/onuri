def sort(pairs):
    # stable insertion sort by key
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
    pairs = []
    for k in range(n):
        pairs.append((host.input(1 + 2 * k), host.input(2 + 2 * k)))
    sort(pairs)
    distinct = 0
    prev = None
    for key, value in pairs:
        host.output(value)
        if key != prev:
            distinct += 1
            prev = key
    host.output(distinct)


main()
