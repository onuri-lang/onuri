def main():
    for i in range(host.input_len()):
        x = host.input(i)
        ones, rev, low = 0, 0, 32
        for b in range(32):
            if (x >> b) & 1:
                ones += 1
                rev |= 1 << (31 - b)
                if low == 32:
                    low = b
        host.output(ones)
        host.output(rev)
        host.output(low)


main()
