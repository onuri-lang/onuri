"""Turning a plan into output words, checking every rule on the way."""
import host
from chip import find_slot

NONE = 4294967295


def render(chip, steps, M, seq):
    """Replay the plan from an empty chip; return the output words or None if any rule breaks."""
    P, S, W = chip.P, chip.S, chip.W
    pages = [[] for _ in range(P)]
    cnt = [0] * P
    out = []
    for st, node in zip(steps, seq):
        acts = node.acts
        if len(acts) > M:
            return None
        out.append(len(acts))
        for a in acts:
            if a[0] == 1:
                _, src, dst = a
                sp, sj = divmod(src, S)
                dp, dj = divmod(dst, S)
                if sj >= len(pages[sp]) or dj != len(pages[dp]) or dj >= S:
                    return None
                pages[dp].append(pages[sp][sj])
                out.extend((1, src, dst))
            else:
                v = a[1]
                pages[v] = []
                cnt[v] += 1
                if max(cnt) - min(cnt) > W:
                    return None
                out.extend((2, v))
            if not chip.valid(pages, st.need_pre, st.del_pre):
                return None
        if st.writes:
            t = node.target
            if t is None or len(pages[t]) >= S:
                return None
            addr = t * S + len(pages[t])
            pages[t].append(st.num)
            out.append(addr)
        elif st.op == 2:
            out.append(NONE)
        elif st.op in (3, 6):
            if st.query is None:
                out.append(NONE)
            else:
                addr = find_slot(pages, S, st.query)
                if addr is None:
                    return None
                out.append(addr)
        if not chip.valid(pages, st.need_post, st.del_post):
            return None
    if len(out) > 256:
        return None
    return out


def emit(words):
    for w in words:
        host.output(w)
