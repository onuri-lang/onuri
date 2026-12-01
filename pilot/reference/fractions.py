def gcd(a, b):
    while b:
        a, b = b, a % b
    return a


def main():
    num, den = 0, 1
    for i in range(0, host.input_len() - 1, 2):
        p, q = host.input(i), host.input(i + 1)
        num, den = num * q + p * den, den * q
        g = gcd(num, den)
        num, den = num // g, den // g
    host.output(num)
    host.output(den)


main()
