CODE, SLASH, LINE, BLOCK, STAR = range(5)


def main():
    state = CODE
    count = 0

    def emit(v):
        nonlocal count
        host.output(v)
        count += 1

    for i in range(host.input_len()):
        c = host.input(i)
        if state == CODE:
            if c == 47:
                state = SLASH
            else:
                emit(c)
        elif state == SLASH:
            if c == 47:
                state = LINE
            elif c == 42:
                state = BLOCK
            else:
                emit(47)
                emit(c)
                state = CODE
        elif state == LINE:
            if c == 10:
                emit(c)
                state = CODE
        elif state == BLOCK:
            if c == 42:
                state = STAR
        else:  # STAR
            if c == 47:
                state = CODE
            elif c != 42:
                state = BLOCK
    if state == SLASH:
        emit(47)
    host.output(count)


main()
