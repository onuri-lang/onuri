import host


def find_largest(arr):
    best = 0
    for i in range(1, len(arr)):
        if arr[i] > arr[best]:
            best = i
    return best


def main():
    n = host.input(0)
    arr = [host.input(1 + i) for i in range(n)]
    k = host.input(1 + n)
    if n > 0:
        for _ in range(k):
            arr[find_largest(arr)] += 1
    for v in arr:
        host.output(v)


main()
