import host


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
    for i in range(n):
        pairs.append((host.input(1 + 2 * i), host.input(2 + 2 * i)))
    sort(pairs)
    distinct = 0
    for i, (k, v) in enumerate(pairs):
        host.output(v)
        if i == 0 or pairs[i - 1][0] != k:
            distinct += 1
    host.output(distinct)


main()
