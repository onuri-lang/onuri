def main():
    s = float(host.input(0))
    best = s
    host.output(int(s))
    for i in range(1, host.input_len()):
        s = s + (host.input(i) - s) * 0.25
        best = max(best, s)
        host.output(int(s))
    host.output(int(best))


main()
