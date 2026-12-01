import math


def main():
    n = host.input_len()
    s = float(host.input(0))
    best = s
    host.output(int(math.floor(s)))
    for i in range(1, n):
        x = host.input(i)
        s = s + (x - s) * 0.25
        if s > best:
            best = s
        host.output(int(math.floor(s)))
    host.output(int(math.floor(best)))


main()
