def step(c, rule):
    old = c[:]
    n = len(c)
    for i in range(n):
        left = old[i - 1] if i > 0 else 0
        right = old[i + 1] if i + 1 < n else 0
        c[i] = (rule >> (4 * left + 2 * old[i] + right)) & 1


def main():
    rule, steps = host.input(0), host.input(1)
    c = [host.input(i) for i in range(2, host.input_len())]
    for _ in range(steps):
        step(c, rule)
    for x in c:
        host.output(x)
    host.output(sum(c))


main()
