import host

N_CELLS = 64
N_SLOTS = 16


def main():
    cells = [0] * N_CELLS
    owner = [-1] * N_CELLS
    live = [False] * N_SLOTS
    start = [0] * N_SLOTS
    size = [0] * N_SLOTS
    gen = [0] * N_SLOTS

    def first_fit(n):
        run = 0
        for a in range(N_CELLS):
            if owner[a] == -1:
                run += 1
                if run >= n:
                    return a - n + 1
            else:
                run = 0
        return -1

    def valid(h):
        s = h % 16
        g = h // 16
        return live[s] and gen[s] == g

    def runs():
        count = 0
        largest = 0
        run = 0
        for a in range(N_CELLS):
            if owner[a] == -1:
                if run == 0:
                    count += 1
                run += 1
                if run > largest:
                    largest = run
            else:
                run = 0
        return count, largest

    argc = {1: 1, 2: 1, 3: 3, 4: 2, 5: 0, 6: 0, 7: 2, 8: 1}
    total = host.input_len()
    pos = 0
    while pos < total:
        op = host.input(pos)
        pos += 1
        if op not in argc:
            host.output(9)
            return
        k = argc[op]
        if pos + k > total:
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
            a = first_fit(n)
            if a < 0:
                host.output(2)
                continue
            live[slot] = True
            start[slot] = a
            size[slot] = n
            for i in range(a, a + n):
                owner[i] = slot
                cells[i] = 0
            host.output(0)
            host.output(slot + 16 * gen[slot])
        elif op == 2:
            h = args[0]
            if not valid(h):
                host.output(3)
                continue
            s = h % 16
            for i in range(start[s], start[s] + size[s]):
                owner[i] = -1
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
            order = [s for s in range(N_SLOTS) if live[s]]
            order.sort(key=lambda s: start[s])
            new_cells = [0] * N_CELLS
            new_owner = [-1] * N_CELLS
            p = 0
            for s in order:
                for i in range(size[s]):
                    new_cells[p + i] = cells[start[s] + i]
                    new_owner[p + i] = s
                start[s] = p
                p += size[s]
            cells[:] = new_cells
            owner[:] = new_owner
            _, largest = runs()
            host.output(0)
            host.output(largest)
        elif op == 6:
            used = 0
            for a in range(N_CELLS):
                if owner[a] != -1:
                    used += 1
            count, largest = runs()
            host.output(0)
            host.output(used)
            host.output(count)
            host.output(largest)
        elif op == 7:
            h, n = args
            if not valid(h):
                host.output(3)
                continue
            if n < 1 or n > 64:
                host.output(5)
                continue
            s = h % 16
            st = start[s]
            sz = size[s]
            if n <= sz:
                for i in range(st + n, st + sz):
                    owner[i] = -1
                size[s] = n
                host.output(0)
                host.output(st)
                continue
            can_grow = st + n <= N_CELLS
            if can_grow:
                for i in range(st + sz, st + n):
                    if owner[i] != -1:
                        can_grow = False
                        break
            if can_grow:
                for i in range(st + sz, st + n):
                    owner[i] = s
                    cells[i] = 0
                size[s] = n
                host.output(0)
                host.output(st)
                continue
            a = first_fit(n)
            if a < 0:
                host.output(2)
                continue
            old = [cells[st + i] for i in range(sz)]
            for i in range(st, st + sz):
                owner[i] = -1
            for i in range(n):
                owner[a + i] = s
                cells[a + i] = old[i] if i < sz else 0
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
            total_sum = 0
            for i in range(start[s], start[s] + size[s]):
                total_sum = (total_sum + cells[i]) % 4294967296
            host.output(0)
            host.output(total_sum)

    live_count = 0
    used = 0
    for s in range(N_SLOTS):
        if live[s]:
            live_count += 1
            used += size[s]
    host.output(live_count)
    host.output(used)


main()
