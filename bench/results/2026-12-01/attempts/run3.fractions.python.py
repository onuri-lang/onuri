import host


def gcd(a, b):
    while b:
        a, b = b, a % b
    return a


def main():
    n = host.input_len()
    num, den = 0, 1
    for i in range(0, n - 1, 2):
        a = host.input(i)
        b = host.input(i + 1)
        num = num * b + a * den
        den = den * b
        g = gcd(num, den)
        num //= g
        den //= g
    host.output(num)
    host.output(den)


main()
