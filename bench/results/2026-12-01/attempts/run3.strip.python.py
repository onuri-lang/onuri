import host

CODE, SLASH, LINE, BLOCK, BLOCK_STAR = range(5)


def main():
    state = CODE
    count = 0
    for i in range(host.input_len()):
        c = host.input(i)
        if state == CODE:
            if c == 47:
                state = SLASH
            else:
                host.output(c)
                count += 1
        elif state == SLASH:
            if c == 47:
                state = LINE
            elif c == 42:
                state = BLOCK
            else:
                host.output(47)
                host.output(c)
                count += 2
                state = CODE
        elif state == LINE:
            if c == 10:
                host.output(10)
                count += 1
                state = CODE
        elif state == BLOCK:
            if c == 42:
                state = BLOCK_STAR
        else:  # BLOCK_STAR
            if c == 47:
                state = CODE
            elif c != 42:
                state = BLOCK
    if state == SLASH:
        host.output(47)
        count += 1
    host.output(count)


main()
