# SPDX-License-Identifier: GPL-3.0-or-later
"""iradr.py: Adressrechnung der Puffer- und Gruppenspeicherzugriffe. Unser Weg rechnet  Stelle = Nummer*Schritt + Zahl  in 32 Bit und weitet danach auf 64 Bit (sext/zext).
Weil "+ Zahl" ueberlaufen duerfte, kann Apples Uebersetzer die Zahl nicht in den Lesebefehl ziehen und benachbarte Lesungen nicht zusammenfassen.
Fuer gueltige Zugriffe laeuft nichts ueber (kein Puffer hat 2^31 Woerter). nsw/nuw sagt ihm das."""
import collections
from irlocker import GEP,CAST,BIN,LOAD,CMP
def nutzer(m):
    N=collections.defaultdict(list)
    for e in m.ein:
        for v in e.werte(): N[v].append(e)
    return N
def nur_adresse(m,N,v,t=0):
    """Wird v nur zum Adressieren gebraucht (Erweitern, Schieben, Weiterzaehlen, Zeiger) oder ohne Vorzeichen verglichen? Dann darf "laeuft nicht ueber" daran stehen, ohne dass eine andere Rechnung es sieht."""
    if t>8: return False
    for e in N.get(v,()):
        if e.code==GEP or e.code==CMP and 32<=e.teile[2][1]<=37: continue
        if e.code==CAST and e.teile[2][1] in(1,2) or e.code==BIN and e.teile[2][1]==0:
            if nur_adresse(m,N,e.wert,t+1): continue
        return False
    return True
def schieben(m,Z):
    """(Byteadresse + 4*k) >> 2  ->  (Byteadresse >> 2) + k , mit Vorzeichen gerechnet (ashr, nsw, sext): dann sind Nachbarworte fuer den Uebersetzer Nachbarn.
    Gleich fuer JEDEN gueltigen Zugriff, also jede Endadresse A von 0 bis 2^31: Byteadresse = A-4k, auch wenn sie unter 0 liegt (z. B. Feld[i-1], Feld[i] bei i = 0), und floor((A-4k)/4)+k = floor(A/4).
    Die erste Fassung schob ohne Vorzeichen; dort waere genau dieser Fall falsch gewesen."""
    from irlocker import Ein
    V=collections.defaultdict(list);fertig={};N=nutzer(m)
    def zahl(typ,w):
        for v,k in m.konst.items():
            if m.wt[v][1]==typ and k==(7,w): return v
        m.wt.append(('konst',typ));v=len(m.wt)-1;m.konst[v]=(7,w);m.__dict__.setdefault('neukonst',[]).append((v,typ,4,[w<<1]));return v
    for e in m.ein:
        if e.code!=GEP: continue
        for v in e.werte()[1:]:
            d=m.d(v)
            if d is None or d.code!=CAST or d.teile[2][1] not in(1,2): continue
            b=m.d(d.teile[0][1])
            if b is None or b.code!=BIN or b.typ not in m.i32 or b.teile[2][1]!=8 or b.teile[1][1] not in m.konst: continue
            s=m.konst[b.teile[1][1]][1];a=m.d(b.teile[0][1])
            if not 1<=s<=4 or a is None or a.code!=BIN or a.teile[2][1]!=0 or a.teile[1][1] not in m.konst: continue
            K=m.konst[a.teile[1][1]][1]
            if not 0<K<1<<28 or K&((1<<s)-1): continue
            if any(q.code!=GEP for q in N[v]): Z['schieb_geteilt']+=1;continue
            if b.wert not in fertig:
                def neu(code,teile,typ): q=Ein(code,teile,typ=typ);q.wert=len(m.wt);m.wt.append(('ein',typ));m.defs[q.wert]=q;V[id(b)].append(q);return q.wert
                t=neu(BIN,[('t',a.teile[0][1]),('v',b.teile[1][1]),('x',9)],b.typ);fertig[b.wert]=neu(BIN,[('t',t),('v',zahl(b.typ,K>>s)),('x',0),('x',2)],b.typ)
            d.teile=[('t',fertig[b.wert]),d.teile[1],('x',2)];d.neu=True;Z['schieb']+=1
    if V:
        R=[]
        for e in m.ein: R+=V.get(id(e),[]);R.append(e)
        m.ein=R
def ohneueberlauf(m,was=('sext',)):
    Z=collections.Counter()
    if 'schieb' in was: schieben(m,Z)
    N=nutzer(m)
    for e in m.ein:
        if e.code!=GEP: continue
        for v in e.werte()[1:]:
            d=m.d(v)
            if d is None or d.code!=CAST or d.teile[2][1] not in(1,2): continue
            bit=2 if d.teile[2][1]==2 else 1                 # sext: nsw (2), zext: nuw (1)
            if ('sext' if bit==2 else 'zext') not in was: continue
            st=[(d.teile[0][1],0)]
            while st:
                x,t=st.pop();b=m.d(x)
                if b is None or b.code!=BIN or b.typ not in m.i32 or t>4: continue
                o=b.teile[2][1];K=b.teile[1][1] in m.konst
                if o==0:
                    if not nur_adresse(m,N,x): Z['add_geteilt']+=1;continue
                    f=b.teile[3][1] if len(b.teile)>3 else 0
                    if not f&bit: b.teile=b.teile[:3]+[('x',f|bit)];b.neu=True;Z['add']+=1
                    st+=[(b.teile[0][1],t+1),(b.teile[1][1],t+1)]
                elif o in(2,7) and 'mul' in was:
                    f=b.teile[3][1] if len(b.teile)>3 else 0
                    if not f&bit: b.teile=b.teile[:3]+[('x',f|bit)];b.neu=True;Z['mul']+=1
                    if K: st.append((b.teile[0][1],t+1))
    return Z
