import host


def main():
    n = host.input_len()
    if n < 2:
        return
    P = host.input(0)
    Q = host.input(1)
    prob = []  # list of [id, handle], index 0 = LRU
    prot = []
    stats = {"hits": 0, "misses": 0, "evictions": 0}

    def find(seg, fid):
        for i, e in enumerate(seg):
            if e[0] == fid:
                return i
        return -1

    def evict_lru():
        e = prob.pop(0)
        host.file_close(e[1])
        stats["evictions"] += 1

    def demote_lru():
        e = prot.pop(0)
        prob.append(e)
        ev = 0
        if len(prob) > P:
            evict_lru()
            ev = 1
        return ev

    for i in range(2, n):
        r = host.input(i)
        if r < 100:
            j = find(prot, r)
            if j >= 0:
                e = prot.pop(j)
                prot.append(e)
                stats["hits"] += 1
            else:
                j = find(prob, r)
                if j >= 0:
                    e = prob.pop(j)
                    if len(prot) >= Q:
                        demote_lru()
                    prot.append(e)
                    stats["hits"] += 1
                else:
                    stats["misses"] += 1
                    if len(prob) >= P:
                        evict_lru()
                    h = host.file_open(r)
                    e = [r, h]
                    prob.append(e)
            host.output(host.file_read(e[1]))
        elif r < 200:
            fid = r - 100
            j = find(prob, fid)
            if j >= 0:
                e = prob.pop(j)
                host.file_close(e[1])
                host.output(1)
            else:
                j = find(prot, fid)
                if j >= 0:
                    e = prot.pop(j)
                    host.file_close(e[1])
                    host.output(1)
                else:
                    host.output(0)
        elif r == 200:
            cnt = 0
            for e in prob:
                host.file_close(e[1])
                cnt += 1
            for e in prot:
                host.file_close(e[1])
                cnt += 1
            prob.clear()
            prot.clear()
            host.output(cnt)
        elif r == 201:
            host.output(len(prob))
            host.output(len(prot))
        elif 301 <= r <= 304:
            P = r - 300
            cnt = 0
            while len(prob) > P:
                evict_lru()
                cnt += 1
            host.output(cnt)
        elif 401 <= r <= 404:
            Q = r - 400
            cnt = 0
            while len(prot) > Q:
                cnt += demote_lru()
            host.output(cnt)

    for e in prob:
        host.file_close(e[1])
    for e in prot:
        host.file_close(e[1])
    prob.clear()
    prot.clear()
    host.output(stats["hits"])
    host.output(stats["misses"])
    host.output(stats["evictions"])


main()
