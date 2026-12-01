def fletcher16(data, start, end):
    a = 0
    b = 0
    for i in range(start, end):
        a = (a + data[i]) % 255
        b = (b + a) % 255
    return b * 256 + a


def main():
    n = host.input_len()
    data = bytearray(host.input(i) for i in range(n))
    half = n // 2
    host.output(fletcher16(data, 0, n))
    host.output(fletcher16(data, 0, half))
    host.output(fletcher16(data, half, n))


main()
