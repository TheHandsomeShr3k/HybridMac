# SPDX-License-Identifier: GPL-3.0-or-later
"""bitstrom.py: LLVM-Bitcode als Bloecke und Saetze lesen und bitgenau wieder schreiben (nur was hier gebraucht wird).

Grund: Apples Shader-Compiler nimmt nur Bitcode mit typisierten Zeigern an. Heutiges LLVM schreibt den nicht mehr (XPC_ERROR_CONNECTION_INTERRUPTED).
Deshalb bleibt die Originaldatei erhalten, und nur einzelne Saetze des Funktionsblocks werden getauscht, eingefuegt oder weggelassen.
"""
import struct
class Leser:
    def __init__(s,b): s.z=int.from_bytes(b,'little');s.p=0;s.n=len(b)*8
    def fix(s,w): v=(s.z>>s.p)&((1<<w)-1) if w else 0;s.p+=w;return v
    def vbr(s,w):
        v=0;k=0;h=1<<(w-1)
        while 1:
            c=s.fix(w);v|=(c&(h-1))<<k;k+=w-1
            if not c&h: return v
class Schnell(Leser):
    """wie Leser, aber mit 64-Bit-Fenstern statt einer riesigen Zahl (viel schneller)"""
    def __init__(s,b): s.b=bytes(b)+b'\0'*16;s.p=0;s.n=len(b)*8
    def fix(s,w):
        if not w: return 0
        i=s.p>>3;v=(int.from_bytes(s.b[i:i+13],'little')>>(s.p&7))&((1<<w)-1);s.p+=w;return v
class Block:
    def __init__(s,nr,breite): s.nr=nr;s.breite=breite;s.teile=[];s.abk=[]
class Satz:
    __slots__=('abk','code','ops','blob','feld')
    def __init__(s,abk,code,ops,blob=None): s.abk=abk;s.code=code;s.ops=ops;s.blob=blob;s.feld=None
FEST,VBR,FOLGE,C6,BLOB=1,2,3,4,5
Z6='abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._'
def lies(b):
    """Gibt (Vorspann, Wurzelbloecke) zurueck; b beginnt mit 'BC' C0DE."""
    r=Schnell(b);assert r.fix(32)==0xdec04342;info={}
    def abkuerzung():
        n=r.vbr(5);o=[]
        while len(o)<n:
            if r.fix(1): o.append(('L',r.vbr(8)));continue
            e=r.fix(3);w=r.vbr(5) if e in(FEST,VBR) else 0;o.append((e,w))
        return o
    def einzel(e,w): return r.fix(w) if e==FEST else r.vbr(w) if e==VBR and w else ord(Z6[r.fix(6)]) if e==C6 else 0
    def block(nr,br):
        B=Block(nr,br);B.abk=list(info.get(nr,[]));ziel=None
        while 1:
            a=r.fix(br)
            if a==0: r.p=(r.p+31)&~31;return B
            if a==1:
                n=r.vbr(8);w=r.vbr(4);r.p=(r.p+31)&~31;r.fix(32);B.teile.append(block(n,w));continue
            if a==2:
                k=abkuerzung();B.teile.append(('abk',k))
                if nr==0: info.setdefault(ziel,[]).append(k)
                else: B.abk.append(k)
                continue
            if a==3:
                c=r.vbr(6);n=r.vbr(6);S=Satz(3,c,[r.vbr(6) for _ in range(n)])
            else:
                k=B.abk[a-4];v=[];bl=None;i=0
                while i<len(k):
                    e,w=k[i]
                    if e=='L': v.append(w)
                    elif e==FOLGE: n=r.vbr(6);e2,w2=k[i+1];v+=[einzel(e2,w2) for _ in range(n)];i+=1
                    elif e==BLOB: n=r.vbr(6);r.p=(r.p+31)&~31;j=r.p>>3;bl=r.b[j:j+n];r.p+=n*8;r.p=(r.p+31)&~31
                    else: v.append(einzel(e,w))
                    i+=1
                S=Satz(a,v[0],v[1:],bl)
            if nr==0 and S.code==1: ziel=S.ops[0]
            B.teile.append(S)
    W=[]
    while r.p+32<=r.n and r.fix(2)==1:
        n=r.vbr(8);w=r.vbr(4);r.p=(r.p+31)&~31;r.fix(32);W.append(block(n,w))
    return W
class Schreiber:
    def __init__(s): s.w=[];s.a=0;s.k=0
    def fix(s,v,w):
        s.a|=(v&((1<<w)-1))<<s.k;s.k+=w
        while s.k>=32: s.w.append(s.a&0xffffffff);s.a>>=32;s.k-=32
    def vbr(s,v,w):
        h=1<<(w-1)
        while v>=h: s.fix((v&(h-1))|h,w);v>>=w-1
        s.fix(v,w)
    def eben(s):
        if s.k: s.fix(0,32-s.k)
    def pos(s): return len(s.w)*32+s.k
def schreibe(W,merke=None):
    """W wieder als Bitstrom. merke(Satz, Bitstelle des letzten festen Feldes) fuer Lageangaben."""
    o=Schreiber();o.fix(0xdec04342,32);info={}
    def abk(k):
        o.vbr(len(k),5)
        for e,w in k:
            if e=='L': o.fix(1,1);o.vbr(w,8)
            else:
                o.fix(0,1);o.fix(e,3)
                if e in(FEST,VBR): o.vbr(w,5)
    def einzel(v,e,w):
        if e==FEST: o.fix(v,w)
        elif e==VBR: o.vbr(v,w)
        elif e==C6: o.fix(Z6.index(chr(v)),6)
    def block(B,aussen):
        o.fix(1,aussen);o.vbr(B.nr,8);o.vbr(B.breite,4);o.eben();B.lage=len(o.w);o.w.append(0);A=list(info.get(B.nr,[]));ziel=None
        for t in B.teile:
            if isinstance(t,Block): block(t,B.breite);continue
            if isinstance(t,tuple):
                o.fix(2,B.breite);abk(t[1])
                if B.nr==0: info.setdefault(ziel,[]).append(t[1])
                else: A.append(t[1])
                continue
            o.fix(t.abk,B.breite)
            if t.abk==3:
                o.vbr(t.code,6);o.vbr(len(t.ops),6)
                for v in t.ops: o.vbr(v,6)
            else:
                k=A[t.abk-4];v=[t.code]+t.ops;j=0;i=0
                while i<len(k):
                    e,w=k[i]
                    if e=='L': assert v[j]==w;j+=1
                    elif e==FOLGE:
                        n=len(v)-j;o.vbr(n,6)
                        for x in v[j:]: einzel(x,*k[i+1])
                        j+=n;i+=1
                    elif e==BLOB:
                        o.vbr(len(t.blob),6);o.eben()
                        p=t.blob+b'\0'*(-len(t.blob)%4);o.w+=struct.unpack('<%dI'%(len(p)//4),p)
                    else: t.feld=(o.pos(),w);einzel(v[j],e,w);j+=1
                    i+=1
                assert j==len(v),(t.code,t.ops[:4],k)
            if B.nr==0 and t.code==1: ziel=t.ops[0]
        o.fix(0,B.breite);o.eben();o.w[B.lage]=len(o.w)-B.lage-1
    for B in W: block(B,2)
    o.eben();return o
def bytes_(o): return struct.pack('<%dI'%len(o.w),*o.w)
def setze32(o,t,wert):
    """ein festes 32-Bit-Feld nachtraeglich fuellen (muss an einer Wortgrenze liegen)"""
    p,w=t.feld;assert w==32
    for i in range(32):
        q=p+i;o.w[q>>5]=o.w[q>>5]&~(1<<(q&31))|(((wert>>i)&1)<<(q&31))
