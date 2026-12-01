CODE, LINE, BLOCK = 0, 1, 2


def main():
    src = [host.input(i) for i in range(host.input_len())]

    def at(i):
        return src[i] if i < len(src) else 0

    state, kept, i = CODE, 0, 0
    while i < len(src):
        c = at(i)
        if state == CODE:
            if c == ord("/") and at(i + 1) == ord("/"):
                state, i = LINE, i + 2
            elif c == ord("/") and at(i + 1) == ord("*"):
                state, i = BLOCK, i + 2
            else:
                host.output(c)
                kept += 1
                i += 1
        elif state == LINE:
            if c == 10:
                state = CODE
            else:
                i += 1
        else:
            if c == ord("*") and at(i + 1) == ord("/"):
                state, i = CODE, i + 2
            else:
                i += 1
    host.output(kept)


main()
