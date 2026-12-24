# SPDX-License-Identifier: GPL-3.0-or-later
"""irkonst.py: Versuch "Festwerte vorab". Puffer, die ein Shader nur liest und deren Adresse er fertig aus der Heftliste bekommt, werden als Konstantenspeicher
gelesen (Adressraum 2) statt als allgemeiner GPU-Speicher (Adressraum 1). Gelesen wird dieselbe Adresse mit demselben Befehl, es aendert sich keine Rechnung.
Zweck: Apples Compiler darf Werte aus Konstantenspeicher einmal je Auftrag vorab in feste Register holen, aus allgemeinem Speicher nicht.

wandle(pfad | bytes) -> (bytes, Zaehler). Arbeitet auf dem fertigen Bitcode; Reihenfolge und Zahl der Lesungen bleiben, nur Zeigertypen aendern sich."""
import sys,collections
from pathlib import Path
import irbau as ib,bitstrom as bs
from irexakt import Modul
from irlocker import Ein,schreibe,CAST,GEP,LOAD,CALL
ZEIGER=8
class Typen:
    """Typtabelle mit angehaengten neuen Zeigertypen; vorhandene Nummern bleiben."""
    def __init__(s,m):
        s.m=m;s.T=next(b for b in m.mod.teile if isinstance(b,bs.Block) and b.nr==17);s.neu=0
        s.nach={(q[1][0],q[1][1]):i for i,q in reversed(list(enumerate(m.typen))) if q[0]==ZEIGER}
    def zeiger(s,auf,raum):
        k=(auf,raum)
        if k not in s.nach:
            s.T.teile.append(bs.Satz(3,ZEIGER,[auf,raum]));s.nach[k]=len(s.m.typen);s.m.typen.append((ZEIGER,[auf,raum]));s.neu+=1
        return s.nach[k]
    def fertig(s):
        n=next(t for t in s.T.teile if isinstance(t,bs.Satz) and t.code==1);n.ops=[len(s.m.typen)]+n.ops[1:]
def umstellen(m,nurfest=False,grenze=None):
    Z=collections.Counter();U=collections.defaultdict(list);typ=m.typen
    for e in m.ein:
        for v in e.werte(): U[v].append(e)
    def as_(t): return typ[t][1][1] if t is not None and t>=0 and typ[t][0]==ZEIGER else None
    T=Typen(m);plan=[]
    for e in m.ein:
        if e.code!=LOAD or as_(e.typ)!=1 or as_(m.wt[e.teile[0][1]][1])!=2: continue
        ab=[e.wert];casts=[];ok=True;ld=0;var=0
        while ab and ok:
            for q in U[ab.pop()]:
                if q.code==CAST and q.teile[2][1]==11 and as_(q.typ)==1: casts.append(q);ab.append(q.wert)
                elif q.code==GEP and q.teile[2][1] in(e.wert,) or q.code==GEP: ab.append(q.wert);var+=any(t[1] not in m.konst for t in q.teile[3:] if t[0]!='x')
                elif q.code==LOAD and typ[q.typ][0]!=ZEIGER and q.teile[-1]==('x',0): ld+=1
                else: ok=False;Z['nein_'+(m.ruf(q) if q.code==CALL else 'satz%d'%q.code)]+=1;break
        if ok and ld and not(nurfest and var): plan.append((ld,e,casts))
    if grenze is not None: plan=grenze(sorted(plan,key=lambda x:-x[0]))
    E={}
    for ld,e,casts in plan:
        ziel=T.zeiger(typ[e.typ][1][0],2);zz=T.zeiger(ziel,2);p=e.teile[0]
        c=Ein(CAST,[('t',p[1]),('x',zz),('x',11)],typ=zz);c.wert=len(m.wt);m.wt.append(('ein',zz));m.defs[c.wert]=c;E[id(e)]=c
        e.teile=[('t',c.wert),('x',ziel)]+e.teile[2:];e.typ=ziel;e.neu=True;m.wt[e.wert]=('ein',ziel);Z['basen']+=1;Z['lesungen']+=ld
        for q in casts: t=T.zeiger(typ[q.typ][1][0],2);q.teile=[q.teile[0],('x',t),q.teile[2]];q.typ=t;q.neu=True;m.wt[q.wert]=('ein',t)
    if E:
        N=[]
        for e in m.ein:
            if id(e) in E: N.append(E[id(e)])
            N.append(e)
        m.ein=N;T.fertig()
    return Z
def wandle(q,nurfest=False,grenze=None):
    if isinstance(q,(bytes,bytearray)): i=q.find(b'MTLB');K,L=q[:i],q[i:]
    else: K,L=ib.lies(q)
    bc=ib.bitcode(L);m=Modul(bc)
    if not m.einfach: return K+L,collections.Counter(mehrere=1)
    Z=umstellen(m,nurfest,grenze)
    return (ib.setze(K,L,schreibe(m,bc)) if Z['basen'] else K+L),Z
if __name__=='__main__':
    b,Z=wandle(sys.argv[1],grenze=(lambda P:P[-int(sys.argv[3]):]) if len(sys.argv)>3 else None);open(sys.argv[2],'wb').write(b);print(Path(sys.argv[1]).name[:20],dict(Z))
