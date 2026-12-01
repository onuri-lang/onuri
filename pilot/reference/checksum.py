def fletcher(d, start, end):
    a = b = 0
    for i in range(start, end):
        a = (a + d[i]) % 255
        b = (b + a) % 255
    return b * 256 + a


def main():
    n = host.input_len()
    buf = [host.input(i) for i in range(n)]
    h = n // 2
    host.output(fletcher(buf, 0, n))
    host.output(fletcher(buf, 0, h))
    host.output(fletcher(buf, h, n))


main()
