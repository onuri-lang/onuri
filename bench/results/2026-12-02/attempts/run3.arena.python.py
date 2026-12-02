import host

N_CELLS = 64
N_SLOTS = 16


def main():
    cells = [0] * N_CELLS
    live = [False] * N_SLOTS
    start = [0] * N_SLOTS
    size = [0] * N_SLOTS
    gen = [0] * N_SLOTS

    def owner_map(exclude=-1):
        taken = [False] * N_CELLS
        for s in range(N_SLOTS):
            if live[s] and s != exclude:
                for a in range(start[s], start[s] + size[s]):
                    taken[a] = True
        return taken

    def first_fit(n, taken):
        a = 0
        while a + n <= N_CELLS:
            ok = True
            for i in range(a, a + n):
                if taken[i]:
                    ok = False
                    a = i + 1
                    break
            if ok:
                return a
        return -1

    def valid(h):
        s = h % 16
        return live[s] and gen[s] == h // 16

    def free_runs(taken):
        runs = 0
        largest = 0
        cur = 0
        for i in range(N_CELLS):
            if not taken[i]:
                cur += 1
            else:
                if cur > 0:
                    runs += 1
                    if cur > largest:
                        largest = cur
                cur = 0
        if cur > 0:
            runs += 1
            if cur > largest:
                largest = cur
        return runs, largest

    nargs = {1: 1, 2: 1, 3: 3, 4: 2, 5: 0, 6: 0, 7: 2, 8: 1}

    length = host.input_len()
    pos = 0
    while pos < length:
        op = host.input(pos)
        pos += 1
        if op not in nargs:
            host.output(9)
            return
        k = nargs[op]
        if pos + k > length:
            host.output(9)
            return
        args = [host.input(pos + i) for i in range(k)]
        pos += k

        if op == 1:
            n = args[0]
            if n < 1 or n > 64:
                host.output(5)
                continue
            slot = -1
            for s in range(N_SLOTS):
                if not live[s]:
                    slot = s
                    break
            if slot < 0:
                host.output(1)
                continue
            a = first_fit(n, owner_map())
            if a < 0:
                host.output(2)
                continue
            live[slot] = True
            start[slot] = a
            size[slot] = n
            for i in range(a, a + n):
                cells[i] = 0
            host.output(0)
            host.output(slot + 16 * gen[slot])
        elif op == 2:
            h = args[0]
            if not valid(h):
                host.output(3)
                continue
            s = h % 16
            live[s] = False
            gen[s] += 1
            host.output(0)
        elif op == 3:
            h, off, v = args
            if not valid(h):
                host.output(3)
                continue
            s = h % 16
            if off >= size[s]:
                host.output(4)
                continue
            cells[start[s] + off] = v
            host.output(0)
        elif op == 4:
            h, off = args
            if not valid(h):
                host.output(3)
                continue
            s = h % 16
            if off >= size[s]:
                host.output(4)
                continue
            host.output(0)
            host.output(cells[start[s] + off])
        elif op == 5:
            order = sorted([s for s in range(N_SLOTS) if live[s]], key=lambda s: start[s])
            nxt = 0
            for s in order:
                old = start[s]
                if old != nxt:
                    for i in range(size[s]):
                        cells[nxt + i] = cells[old + i]
                    start[s] = nxt
                nxt += size[s]
            _, largest = free_runs(owner_map())
            host.output(0)
            host.output(largest)
        elif op == 6:
            taken = owner_map()
            used = sum(1 for t in taken if t)
            runs, largest = free_runs(taken)
            host.output(0)
            host.output(used)
            host.output(runs)
            host.output(largest)
        elif op == 7:
            h, n = args
            if not valid(h):
                host.output(3)
                continue
            s = h % 16
            if n < 1 or n > 64:
                host.output(5)
                continue
            st = start[s]
            sz = size[s]
            if n <= sz:
                size[s] = n
                host.output(0)
                host.output(st)
                continue
            others = owner_map(exclude=s)
            if st + n <= N_CELLS and all(not others[i] for i in range(st + sz, st + n)):
                for i in range(st + sz, st + n):
                    cells[i] = 0
                size[s] = n
                host.output(0)
                host.output(st)
                continue
            taken = owner_map()
            a = first_fit(n, taken)
            if a < 0:
                host.output(2)
                continue
            old = cells[st:st + sz]
            for i in range(sz):
                cells[a + i] = old[i]
            for i in range(a + sz, a + n):
                cells[i] = 0
            start[s] = a
            size[s] = n
            host.output(0)
            host.output(a)
        elif op == 8:
            h = args[0]
            if not valid(h):
                host.output(3)
                continue
            s = h % 16
            total = 0
            for i in range(start[s], start[s] + size[s]):
                total = (total + cells[i]) & 0xFFFFFFFF
            host.output(0)
            host.output(total)

    count = 0
    used = 0
    for s in range(N_SLOTS):
        if live[s]:
            count += 1
            used += size[s]
    host.output(count)
    host.output(used)


main()
