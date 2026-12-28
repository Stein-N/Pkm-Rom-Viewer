from ctr import *
import re
from collections import defaultdict,Counter
o=Rom('as'); O=o.garc('a/0/0/8'); r=Rom('s'); G=r.garc('a/0/9/4')
def frames_o(d):
    n=u32(d,0); out={}
    for i in range(1,n):
        a=u32(d,4+4*i)
        if a: out[i-1]=u16(d,a+2)
    return out
names={}
OR={}
for i in range(3,3+8*700,8):
    q=pack(O.get(i)); 
    if not q: continue
    m=re.search(rb'pm\d{4}_\d\d',bytes(O.get(i))); 
    if not m: continue
    fr={}
    for k in (5,6,7):
        x=O.get(i+k); p=pack(x) if x else None
        if not p or len(p[1])<1 or p[1][0] is None: continue
        try: f=frames_o(bytes(p[1][0]))
        except Exception: continue
        fr[k]=f
    OR[m[0]]=fr
print(len(OR))
SM={}
C=defaultdict(Counter); N=Counter()
for i in range(1,1+9*700,9):
    m=re.search(rb'pm\d{4}_\d\d',bytes(G.get(i))[:0x4000] if G.get(i) else b'')
    if not m or m[0] not in OR: continue
    for k in (4,5,6,7):
        x=G.get(i+k); p=pack(x) if x else None
        if not p: continue
        for j,b in enumerate(p[1]):
            if b is None or len(b)<60 or u32(b,0)!=0x60000: continue
            f=u32(b,u32(b,16)); N[k,j]+=1
            for ok,fr in OR[m[0]].items():
                for oj,of in fr.items():
                    if of==f and f>1: C[k,j][ok,oj]+=1
for k in sorted(N): print(k,N[k],[(a,b) for a,b in C[k].most_common(3)])
