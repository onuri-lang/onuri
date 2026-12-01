import host


def step(rule, cells):
    n = len(cells)
    out = []
    for i in range(n):
        left = cells[i - 1] if i > 0 else 0
        right = cells[i + 1] if i < n - 1 else 0
        k = 4 * left + 2 * cells[i] + right
        out.append((rule >> k) & 1)
    return out


def main():
    n = host.input_len()
    rule = host.input(0)
    steps = host.input(1)
    cells = [host.input(i) for i in range(2, n)]
    for _ in range(steps):
        cells = step(rule, cells)
    for c in cells:
        host.output(c)
    host.output(sum(cells))


main()
