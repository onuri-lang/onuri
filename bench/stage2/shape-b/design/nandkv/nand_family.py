"""The separating family of ADR-0056 amendment 2 item 2, by parameters, with the SNAP clause read
as the judge suggested (pinned): a case is in the family when
  - P <= 4,
  - M <= S + 1, and
  - design G's output (nand_ref.run) has an ERASE while a snapshot is live
    (an ERASE among the actions of a command before which some SNAP has not been FREEd).

member(words) -> bool; why(words) -> the three clauses."""
import sys

sys.path.insert(0, __file__.rsplit("/", 1)[0])
from nand_ref import run  # noqa: E402

AR = {1: 2, 2: 1, 3: 1, 4: 0, 5: 1, 6: 2}


def erase_under_snapshot(w, out):
    i, pos, live, nsnap = 4, 0, set(), 0
    while i < len(w):
        op = w[i]
        a = w[i + 1:i + 1 + AR[op]]
        i += 1 + AR[op]
        A = out[pos]
        pos += 1
        for _ in range(A):
            if out[pos] == 1:
                pos += 3
            else:
                if live:
                    return True
                pos += 2
        if op in (1, 2, 3, 6):
            pos += 1
        if op == 4:
            nsnap += 1
            live.add(nsnap)
        elif op == 5:
            live.discard(a[0])
    return False


def why(w):
    P, S, W, M = w[:4]
    return P <= 4, M <= S + 1, erase_under_snapshot(w, run(w))


def member(w):
    return all(why(w))
