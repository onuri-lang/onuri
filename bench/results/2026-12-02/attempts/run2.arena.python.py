import host

CELLS = 64
SLOTS = 16


def main():
    mem = [0] * CELLS
    live = [False] * SLOTS
    start = [0] * SLOTS
    size = [0] * SLOTS
    gen = [0] * SLOTS

    def taken_map():
        t = [False] * CELLS
        for s in range(SLOTS):
            if live[s]:
                for a in range(start[s], start[s] + size[s]):
                    t[a] = True
        return t

    def first_fit(n):
        t = taken_map()
        run = 0
        for a in range(CELLS):
            if t[a]:
                run = 0
            else:
                run += 1
                if run == n:
                    return a - n + 1
        return -1

    def valid(h):
        s = h % 16
        return live[s] and gen[s] == h // 16

    def runs():
        t = taken_map()
        used = 0
        count = 0
        largest = 0
        cur = 0
        for a in range(CELLS):
            if t[a]:
                used += 1
                cur = 0
            else:
                if cur == 0:
                    count += 1
                cur += 1
                if cur > largest:
                    largest = cur
        return used, count, largest

    n_in = host.input_len()
    i = 0
    out = host.output

    while i < n_in:
        op = host.input(i)
        argc = {1: 1, 2: 1, 3: 3, 4: 2, 5: 0, 6: 0, 7: 2, 8: 1}.get(op)
        if argc is None or i + 1 + argc > n_in:
            out(9)
            return
        args = [host.input(i + 1 + k) for k in range(argc)]
        i += 1 + argc

        if op == 1:
            n = args[0]
            if n < 1 or n > 64:
                out(5)
                continue
            slot = -1
            for s in range(SLOTS):
                if not live[s]:
                    slot = s
                    break
            if slot < 0:
                out(1)
                continue
            a = first_fit(n)
            if a < 0:
                out(2)
                continue
            live[slot] = True
            start[slot] = a
            size[slot] = n
            for c in range(a, a + n):
                mem[c] = 0
            out(0)
            out(slot + 16 * gen[slot])
        elif op == 2:
            h = args[0]
            if not valid(h):
                out(3)
                continue
            s = h % 16
            live[s] = False
            gen[s] += 1
            out(0)
        elif op == 3:
            h, off, v = args
            if not valid(h):
                out(3)
                continue
            s = h % 16
            if off >= size[s]:
                out(4)
                continue
            mem[start[s] + off] = v
            out(0)
        elif op == 4:
            h, off = args
            if not valid(h):
                out(3)
                continue
            s = h % 16
            if off >= size[s]:
                out(4)
                continue
            out(0)
            out(mem[start[s] + off])
        elif op == 5:
            order = sorted([s for s in range(SLOTS) if live[s]], key=lambda s: start[s])
            pos = 0
            for s in order:
                src = start[s]
                if src != pos:
                    for k in range(size[s]):
                        mem[pos + k] = mem[src + k]
                start[s] = pos
                pos += size[s]
            _, _, largest = runs()
            out(0)
            out(largest)
        elif op == 6:
            used, count, largest = runs()
            out(0)
            out(used)
            out(count)
            out(largest)
        elif op == 7:
            h, n = args
            if not valid(h):
                out(3)
                continue
            if n < 1 or n > 64:
                out(5)
                continue
            s = h % 16
            st = start[s]
            sz = size[s]
            if n <= sz:
                size[s] = n
                out(0)
                out(st)
                continue
            t = taken_map()
            ok = st + n <= CELLS
            if ok:
                for c in range(st + sz, st + n):
                    if t[c]:
                        ok = False
                        break
            if ok:
                for c in range(st + sz, st + n):
                    mem[c] = 0
                size[s] = n
                out(0)
                out(st)
                continue
            a = first_fit(n)
            if a < 0:
                out(2)
                continue
            old = mem[st:st + sz]
            for k in range(sz):
                mem[a + k] = old[k]
            for k in range(sz, n):
                mem[a + k] = 0
            start[s] = a
            size[s] = n
            out(0)
            out(a)
        elif op == 8:
            h = args[0]
            if not valid(h):
                out(3)
                continue
            s = h % 16
            tot = 0
            for c in range(start[s], start[s] + size[s]):
                tot = (tot + mem[c]) % 4294967296
            out(0)
            out(tot)

    cnt = 0
    used = 0
    for s in range(SLOTS):
        if live[s]:
            cnt += 1
            used += size[s]
    out(cnt)
    out(used)


main()
