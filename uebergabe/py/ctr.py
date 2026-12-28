import mmap,struct,sys,glob,os
D=os.environ.get('GAMES','E:/PkmViewer/Games')+'/3ds/'
N={'x':'Pokemon X ','y':'Pokemon Y ','or':'Omega Ruby','as':'Alpha Sapphire','s':'mon Sun','m':'mon Moon','us':'Ultra Sun','um':'Ultra Moon'}
u8=lambda d,p:d[p]
u16=lambda d,p:struct.unpack_from('<H',d,p)[0]
s16=lambda d,p:struct.unpack_from('<h',d,p)[0]
u32=lambda d,p:struct.unpack_from('<I',d,p)[0]
i32=lambda d,p:struct.unpack_from('<i',d,p)[0]
u64=lambda d,p:struct.unpack_from('<Q',d,p)[0]
f32=lambda d,p:struct.unpack_from('<f',d,p)[0]
def lz11(d):
    n=u32(d,0)>>8; p=4
    if n==0: n=u32(d,4); p=8
    o=bytearray()
    while len(o)<n:
        fl=d[p]; p+=1
        for b in range(8):
            if len(o)>=n: break
            if fl&(0x80>>b):
                a=d[p]>>4
                if a==0:
                    l=((d[p]&15)<<4|d[p+1]>>4)+0x11; off=((d[p+1]&15)<<8|d[p+2])+1; p+=3
                elif a==1:
                    l=((d[p]&15)<<12|d[p+1]<<4|d[p+2]>>4)+0x111; off=((d[p+2]&15)<<8|d[p+3])+1; p+=4
                else:
                    l=a+1; off=((d[p]&15)<<8|d[p+1])+1; p+=2
                s=len(o)-off
                if off>=l: o+=o[s:s+l]
                else:
                    for i in range(l): o.append(o[s+i])
            else:
                o.append(d[p]); p+=1
    return bytes(o[:n])
def unlz(d):
    if len(d)>4 and d[0]==0x11 and (u32(d,0)>>8)>=len(d)//2 and (u32(d,0)>>8)<len(d)*200:
        try: return lz11(d)
        except Exception: return bytes(d)
    return bytes(d)
class Garc:
    def __init__(s,d):
        assert d[:4]==b'CRAG'
        s.d=d; h=u32(d,4); s.body=u32(d,16); n=u16(d,h+8); f=h+u32(d,h+4)
        s.ver=u16(d,10); s.m=[]
        for i in range(n):
            e=f+12+u32(d,h+12+4*i); bits=u32(d,e); e+=4; l=[]
            for b in range(32):
                if bits>>b&1:
                    l.append((b,s.body+u32(d,e),u32(d,e+8))); e+=12
            s.m.append(l)
    def __len__(s): return len(s.m)
    def raw(s,i,k=0):
        if not s.m[i]: return b''
        _,a,n=s.m[i][k]; return bytes(s.d[a:a+n])
    def get(s,i,k=0): return unlz(s.raw(i,k))
class Rom:
    def __init__(s,name):
        f=[x for x in glob.glob(D+'*') if N[name] in x][0]
        s.f=open(f,'rb'); s.d=mmap.mmap(s.f.fileno(),0,access=mmap.ACCESS_READ); d=s.d
        b=u32(d,0x120)*0x200 if d[0x100:0x104]==b'NCSD' else 0
        s.base=b; s.code_name=d[b+0x150:b+0x160].rstrip(b'\0').decode()
        r=b+u32(d,b+0x1b0)*0x200; blk=1<<u32(d,r+0x4c)
        l3=r+0x60+u32(d,r+8); l3=r+((0x60+u32(d,r+8)+blk-1)//blk*blk)
        dirs=l3+u32(d,l3+12); meta=l3+u32(d,l3+28); data=l3+u32(d,l3+36)
        s.files={}
        st=[(0,'')]
        while st:
            o,pre=st.pop()
            q=u32(d,dirs+o+12)
            while q!=0xffffffff:
                e=meta+q; nl=u32(d,e+28); nm=d[e+32:e+32+nl].decode('utf-16le')
                s.files[pre+nm]=(data+u64(d,e+8),u64(d,e+16)); q=u32(d,e+4)
            c=u32(d,dirs+o+8)
            while c!=0xffffffff:
                e=dirs+c; nl=u32(d,e+20); st.append((c,pre+d[e+24:e+24+nl].decode('utf-16le')+'/')); c=u32(d,e+4)
    def data(s,p):
        a,n=s.files[p]; return memoryview(s.d)[a:a+n]
    def garc(s,p): return Garc(s.data(p))
    def exefs(s):
        b=s.base; e=b+u32(s.d,b+0x1a0)*0x200; o={}
        for i in range(10):
            nm=s.d[e+16*i:e+16*i+8].rstrip(b'\0').decode()
            if nm: o[nm]=bytes(s.d[e+0x200+u32(s.d,e+16*i+8):][:0]) or s.d[e+0x200+u32(s.d,e+16*i+8):e+0x200+u32(s.d,e+16*i+8)+u32(s.d,e+16*i+12)]
        return o
    def code(s):
        c=s.exefs()['.code']
        if s.d[s.base+0x20d]&1: c=blz(c)
        return c
def blz(d):
    n=len(d); a=u32(d,n-8); ex=u32(d,n-4); head=a>>24; size=a&0xffffff
    o=bytearray(d)+bytes(ex); i=n-head; w=n+ex; stop=n-size
    while i>stop:
        i-=1; f=o[i]
        for b in range(8):
            if i<=stop: break
            if f&(0x80>>b):
                i-=2; v=o[i]|o[i+1]<<8; l=(v>>12)+3; off=(v&0xfff)+3
                for _ in range(l):
                    w-=1; o[w]=o[w+off]
            else:
                i-=1; w-=1; o[w]=o[i]
    return bytes(o)
def pack(d):
    if len(d)<8 or not (65<=d[0]<=90 and 65<=d[1]<=90): return None
    n=u16(d,2)
    if n==0 or n>4096 or 4+4*n+4>len(d): return None
    a=[u32(d,4+4*i) for i in range(n+1)]
    if a[0]<4+4*n or any(a[i]>a[i+1] for i in range(n)) or a[-1]>len(d): return None
    return d[:2].decode(),[d[a[i]:a[i+1]] for i in range(n)]
def lines(d):
    n=u16(d,2); s=u32(d,12); k=0x7c89; o=[]
    for i in range(n):
        off=u32(d,s+4+8*i); l=u16(d,s+8+8*i); kk=k; t=[]
        for j in range(l):
            c=u16(d,s+off+2*j)^kk; kk=((kk<<3)|(kk>>13))&0xffff; t.append(c)
        k=(k+0x2983)&0xffff; o.append(t)
    return o
def plain(t):
    o='';i=0
    while i<len(t):
        c=t[i]
        if c==0: break
        if c==0x10:
            n=t[i+1]; o+='{'+' '.join('%04X'%x for x in t[i+2:i+2+n])+'}'; i+=2+n; continue
        o+={0xe07f:'\u202f',0xe08d:'…',0xe08e:'♂',0xe08f:'♀'}.get(c,chr(c)); i+=1
    return o
def text(d): return [plain(t) for t in lines(d)]
def hexd(d,w=16,n=256):
    for i in range(0,min(len(d),n),w): print('%05x '%i,' '.join('%02x'%b for b in d[i:i+w]),''.join(chr(b) if 32<=b<127 else '.' for b in d[i:i+w]))
