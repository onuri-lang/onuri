import json, sys
sys.path.insert(0, '.')
from lower_ref import lower
from lower_check import parse_input
cases = json.load(open('lower-cases.json'))
KINDS={}
def dec(w):
    k, x, y, z = w >> 24, (w >> 16) & 255, (w >> 8) & 255, w & 255
    return {1: f"COMPUTE {x} into r{y}" + (f" from r{z>>4}, r{z&15}" if KINDS.get(x)==1 else ""), 2: f"COPY r{y} <- r{z}",
            3: f"SWAP r{y}, r{z}", 4: f"CALL {x}"}.get(k, str(w))
def explain(w, o):
    p = parse_input(w); pos = 0; parts = []
    KINDS.clear(); KINDS.update({v: kd for b in p["blocks"] for v, kd, _ in b["instrs"]})
    for b, blk in enumerate(p["blocks"]):
        s = []
        if b > 0:
            pr = o[pos:pos+len(blk["params"])]; pos += len(pr)
            s.append("parameters in " + ", ".join(f"r{r}" for r in pr))
        L = o[pos]; pos += 1
        s.append(f"body {L}: " + "; ".join(dec(x) for x in o[pos:pos+L]) if L else "body 0"); pos += L
        e = blk["end"]
        if e[0] == "branch":
            s.append(f"branch register r{o[pos]}"); pos += 1
        for wi in range({"jump":1,"branch":2,"ret":0}[e[0]]):
            M = o[pos]; pos += 1
            s.append(f"{M} moves" + (": " + "; ".join(dec(x) for x in o[pos:pos+M]) if M else "")); pos += M
        parts.append(f"block {b}: " + ", ".join(s))
    return " / ".join(parts) + "."
ex = []
for w in cases["visible"]:
    o = lower(w); ex.append([w, o, explain(w, o)])
json.dump(ex, open('lower-examples.json', 'w'))
for e in ex: print(e[2])
