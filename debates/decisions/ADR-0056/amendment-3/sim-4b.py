import random, itertools
random.seed(1)
pats=list(itertools.product([1,-1],repeat=8))
def exact_p(d):
    nz=[x for x in d if x!=0]
    if not nz: return 1.0
    obs=abs(sum(nz)); n=len(nz)
    c=0
    for s in itertools.product([1,-1],repeat=n):
        if abs(sum(a*b for a,b in zip(s,nz)))>=obs-1e-9: c+=1
    return c/2**n
def binom(p): return sum(random.random()<p for _ in range(12))
N=4000
for p2 in (0.3,0.5,0.7):
    row=[]
    for p1 in (0.6,0.7,0.8,0.9,0.95):
        if p1<=p2: row.append('—'); continue
        ok=0
        for _ in range(N):
            d=[binom(p1)-binom(p2) for _ in range(8)]
            if exact_p(d)<0.05: ok+=1
        row.append(f"{100*ok/N:.0f}%")
    print(p2,row)
