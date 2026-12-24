# SPDX-License-Identifier: GPL-3.0-or-later
"""irkonst2.py: wie irkonst.py, aber mit Budget. Nur ausgewaehlte Lesungen an festen Stellen gehen ueber einen zweiten Zeiger in den Konstantenspeicher:
zuerst die in Schleifen, dann die haeufigsten, hoechstens `budget` Worte (32 Bit). Alle uebrigen Lesungen bleiben Byte fuer Byte wie sie sind."""
import sys,collections
import irbau as ib,bitstrom as bs
from irexakt import Modul
from irlocker import Ein,schreibe,CAST,GEP,LOAD,CALL,BR,SWI,RET
from irkonst import Typen,ZEIGER
def tiefen(m):
    """Schleifentiefe je Anweisung (natuerliche Schleifen ueber Rueckkanten)"""
    blk=[];b=0;enden=[]
    for e in m.ein:
        blk.append(b)
        if e.code in(BR,SWI,RET,15): enden.append(e);b+=1
    N=len(enden);nach=[[] for _ in range(N)]
    for i,e in enumerate(enden):
        x=[t[1] for t in e.teile if t[0]=='x']
        if e.code==BR: nach[i]=[q for q in x[:2]]
        elif e.code==SWI: q=[t for t in e.teile];nach[i]=[t[1] for k,t in enumerate(q) if t[0]=='x' and k>=2 and (k-2)%2==0][:N]
    vor=[[] for _ in range(N)]
    for i,L in enumerate(nach):
        for j in L:
            if 0<=j<N: vor[j].append(i)
    farbe=[0]*N;rueck=[];st=[(0,iter(nach[0]))];farbe[0]=1
    while st:
        i,it=st[-1]
        for j in it:
            if not 0<=j<N: continue
            if farbe[j]==1: rueck.append((i,j))
            elif farbe[j]==0: farbe[j]=1;st.append((j,iter(nach[j])));break
        else: farbe[i]=2;st.pop()
    T=[0]*N;S=collections.defaultdict(set)
    for i,k in rueck:
        g={k};ab=[i]
        while ab:
            q=ab.pop()
            if q in g: continue
            g.add(q);ab+=vor[q]
        S[k]|=g
    for g in S.values():
        for q in g: T[q]+=1
    return [T[b] if b<N else 0 for b in blk],blk
def umstellen(m,budget=64,ab_tiefe=0):
    Z=collections.Counter();U=collections.defaultdict(list);typ=m.typen;pos={id(e):i for i,e in enumerate(m.ein)}
    for e in m.ein:
        for v in e.werte(): U[v].append(e)
    as_=lambda t: typ[t][1][1] if t is not None and t>=0 and typ[t][0]==ZEIGER else None
    tief,blk=tiefen(m);G=collections.defaultdict(list)
    def kette(v):
        """(Basis, Glieder) wenn v = GEP/CAST-Kette mit lauter festen Zahlen ab einem geladenen Zeiger"""
        K=[]
        while 1:
            e=m.d(v)
            if e is None: return None
            if e.code==CAST and e.teile[2][1]==11: K.append(e);v=e.teile[0][1]
            elif e.code==GEP:
                if any(t[1] not in m.konst for t in e.teile[3:] if t[0]!='x'): return None
                K.append(e);v=e.teile[2][1]
            elif e.code==LOAD and as_(e.typ)==1 and as_(m.wt[e.teile[0][1]][1])==2: return e,K[::-1]
            else: return None
    for e in m.ein:
        if e.code!=LOAD or typ[e.typ][0]==ZEIGER or as_(m.wt[e.teile[0][1]][1])!=1 or e.teile[-1]!=('x',0): continue
        k=kette(e.teile[0][1])
        if k is None: continue
        s=(k[0].wert,tuple((g.code,tuple(m.konst[t[1]][1] if t[1] in m.konst else t[1] for t in g.teile if t[0]!='x' and t[1] in m.konst),tuple(t[1] for t in g.teile if t[0]=='x')) for g in k[1]),e.typ)
        G[s].append((e,k))
    def gewicht(L): return sum(8**min(3,t) for t in {blk[pos[id(e)]]:tief[pos[id(e)]] for e,_ in L}.values())
    W=sorted(G.items(),key=lambda x:-gewicht(x[1]));T=Typen(m);NEU=collections.defaultdict(list);bas={};n=0
    for s,L in W:
        if n>=budget: break
        if max(tief[pos[id(e)]] for e,_ in L)<ab_tiefe: continue
        B,K=L[0][1];n+=1
        def neu(code,teile,t): c=Ein(code,teile,typ=t);c.wert=len(m.wt);m.wt.append(('ein',t));m.defs[c.wert]=c;NEU[id(B)].append(c);return c
        if B.wert not in bas:
            ziel=T.zeiger(typ[B.typ][1][0],2);zz=T.zeiger(ziel,2);c=neu(CAST,[('t',B.teile[0][1]),('x',zz),('x',11)],zz);bas[B.wert]=neu(LOAD,[('t',c.wert),('x',ziel)]+B.teile[2:],ziel).wert;Z['basen']+=1
        v=bas[B.wert]
        for g in K:
            if g.code==CAST: t=T.zeiger(typ[g.typ][1][0],2);v=neu(CAST,[('t',v),('x',t),('x',11)],t).wert
            else: t=T.zeiger(typ[g.typ][1][0],2) if as_(g.typ) is not None else -2;v=neu(GEP,[x if i!=2 else ('t',v) for i,x in enumerate(g.teile)],t).wert
        for e,_ in L: e.teile=[('t',v)]+e.teile[1:];e.neu=True;Z['lesungen']+=1
        Z['worte']+=1
    if NEU:
        R=[]
        for e in m.ein: R.append(e);R+=NEU.get(id(e),[])
        m.ein=R;T.fertig()
    return Z
def wandle(q,**k):
    if isinstance(q,(bytes,bytearray)): i=q.find(b'MTLB');K,L=q[:i],q[i:]
    else: K,L=ib.lies(q)
    bc=ib.bitcode(L);m=Modul(bc)
    # zweite Funktion ist nur irconverter_discard (Hilfsfunktion hinter main): bleibt unangetastet
    Z=umstellen(m,**k);return (ib.setze(K,L,schreibe(m,bc)) if Z['basen'] else K+L),Z
if __name__=='__main__':
    b,Z=wandle(sys.argv[1],budget=int(sys.argv[3]));open(sys.argv[2],'wb').write(b);print(sys.argv[1][:20],dict(Z))
