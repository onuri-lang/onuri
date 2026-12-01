def merge(a, b, out):
    i = j = 0
    for k in range(len(out)):
        if j == len(b) or (i < len(a) and a[i] <= b[j]):
            out[k] = a[i]
            i += 1
        else:
            out[k] = b[j]
            j += 1


def main():
    na = host.input(0)
    a = [host.input(1 + i) for i in range(na)]
    nb = host.input(1 + na)
    b = [host.input(2 + na + i) for i in range(nb)]
    out = [0] * (na + nb)
    merge(a, b, out)
    for v in out:
        host.output(v)


main()
