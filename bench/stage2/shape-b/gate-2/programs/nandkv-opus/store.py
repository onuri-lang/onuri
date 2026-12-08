class Step:
    """What one command means for the chip, independent of the chip layout."""
    __slots__ = ("num", "op", "key", "writes", "has_result", "query",
                 "need_pre", "del_pre", "need_post", "del_post", "min_words")


def build_timeline(cmds):
    """Simulate the logical store; return (steps, rec_key, rec_is_value)."""
    store = {}
    snaps = {}
    nsnap = 0
    named = set()
    rec_key = {}
    rec_val = {}
    steps = []

    def needed():
        s = set(store.values())
        for sn in snaps.values():
            s.update(sn.values())
        return frozenset(s)

    def deleted():
        return frozenset(k for k in named if k not in store)

    need = needed()
    dele = deleted()
    for idx, (op, args) in enumerate(cmds):
        num = idx + 1
        st = Step()
        st.num = num
        st.op = op
        st.key = None
        st.writes = False
        st.query = None
        st.has_result = op in (1, 2, 3, 6)
        st.need_pre = need
        st.del_pre = dele
        if op == 1:
            key, val = args
            st.key = key
            st.writes = True
            rec_key[num] = key
            rec_val[num] = True
            store[key] = num
            named.add(key)
        elif op == 2:
            key = args[0]
            st.key = key
            if key in store:
                st.writes = True
                rec_key[num] = key
                rec_val[num] = False
                del store[key]
            named.add(key)
        elif op == 3:
            st.query = store.get(args[0])
        elif op == 4:
            nsnap += 1
            snaps[nsnap] = dict(store)
        elif op == 5:
            del snaps[args[0]]
        elif op == 6:
            st.query = snaps[args[0]].get(args[1])
        need = needed()
        dele = deleted()
        st.need_post = need
        st.del_post = dele
        st.min_words = 1 + (1 if st.has_result else 0)
        steps.append(st)
    return steps, rec_key, rec_val
