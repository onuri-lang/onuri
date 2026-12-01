import host


def main():
    n = host.input_len()
    for i in range(n):
        x = host.input(i)
        count = 0
        rev = 0
        low = 32
        for b in range(32):
            bit = (x >> b) & 1
            if bit:
                count += 1
                if low == 32:
                    low = b
                rev |= 1 << (31 - b)
        host.output(count)
        host.output(rev)
        host.output(low)


main()
