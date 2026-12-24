# SPDX-License-Identifier: GPL-3.0-or-later
"""irentkette.py: die min-Ketten unseres Uebersetzers (legacy_coil.rs, WINMAC_M5_FLOAT_OPT=4) wieder in einzelne, normale Schutzformen zerlegen.
Unser Uebersetzer fasst  p1 = a*b, p2 = p1*c, p3 = p2*d  (jedes mit "0 mal alles = 0") so zusammen:
    t = min(|a|,|b|) ; t = min(t,|a*b|) ; t = min(t,|c|) ; ... ; p3 = t < winzig ? 0 : a*b*c*d
Das kostet zwei min je Malnehmen, und die Pruefung "exakt" erkennt es nicht. Zerlegt steht da
    p1 = (|a|<winzig oder |b|<winzig) ? 0 : a*b ;  p2 = (|p1|<winzig oder |c|<winzig) ? 0 : p1*c ; ...
Beides gibt fuer jede Eingabe dasselbe (min uebergeht NaN genau so, wie der Vergleich mit NaN falsch ist). Danach kann "exakt" pro Produkt entscheiden."""
import collections
from irlocker import Ein,CMP,SEL,BIN,CALL
MIN=0x00800000
def entkette(m):
    Z=collections.Counter()
    if m.i1 is None or not m.f32: return Z
    FM=('air.fast_fmin.f32',);FA=('air.fast_fabs.f32',)
    vorlage=next((e for e in m.ein if m.ruf(e) in FA),None)
    if vorlage is None: return Z
    i=next(i for i,t in enumerate(vorlage.teile) if t[0]=='t');kopf=vorlage.teile[:i+1]
    grenze=None;nach=collections.defaultdict(list);vor=collections.defaultdict(list);P={};betraege={}
    pos={id(e):n for n,e in enumerate(m.ein)}
    def blaetter(v,t=0):
        e=m.d(v);n=m.ruf(e)
        if n in FA: return [m.args(e)[0]]
        if n in FM and t<40:
            L=[]
            for x in m.args(e):
                q=blaetter(x,t+1)
                if q is None: return None
                L+=q
            return L
        return None
    normal=lambda v: v in m.konst and m.konst[v][0]==3 and MIN<=(m.konst[v][1]&0x7fffffff)<0x7f800000
    def erklaert(f,L,t=0):
        """Blaetter, die den Schutz von f ausmachen, oder None. f allein: {f}. f=a*b mit geprueften a und b: {f} und die von a und b"""
        if normal(f): return set()
        if f not in L: return None
        e=m.d(f)
        if m.istmul(e) and t<40:
            a,b=e.werte();A,B=erklaert(a,L,t+1),erklaert(b,L,t+1)
            if A is not None and B is not None and (A or B): return {f}|A|B
        return {f}
    def baue(liste,code,teile,typ): q=Ein(code,teile,typ=typ);q.wert=len(m.wt);m.wt.append(('ein',typ));m.defs[q.wert]=q;liste.append(q);return q.wert
    def klein(liste,x): b=baue(liste,CALL,list(kopf)+[('v',x)],m.f32[0]);return baue(liste,CMP,[('t',b),('v',grenze),('x',4)],m.i1)
    def bedingung(liste,X):
        c=None
        for x in X:
            if normal(x): continue
            k=klein(liste,x);c=k if c is None else baue(liste,BIN,[('t',c),('v',k),('x',11)],m.i1)
        return c
    def kette(f,L,null):
        """Wert der geschuetzten Fassung von f (Produktkette) ; merkt sich jedes Produkt nur einmal je Blattmenge"""
        e=m.d(f);S=erklaert(f,L)
        if S is None or len(S)<=1: return f
        k=(f,frozenset(S))
        if k in P: return P[k]
        a,b=e.werte();A,B=(kette(x,L,null) if not normal(x) else x for x in(a,b));z=nach[id(e)]
        mul=f if (A,B)==(a,b) else baue(z,BIN,[('t',A),('v',B)]+e.teile[2:],e.typ);c=bedingung(z,(A,B));P[k]=baue(z,SEL,[('t',null),('v',mul),('t',c)],e.typ);Z['glieder']+=1;return P[k]
    for e in list(m.ein):
        if e.code!=SEL or e.typ not in m.f32: continue
        w,y,c=[t[1] for t in e.teile[:3]];q=m.d(c);mul=m.d(y)
        if q is None or q.code!=CMP or q.teile[2][1]!=4 or m.konst.get(q.teile[1][1])!=(3,MIN) or m.konst.get(w)!=(3,0) or not m.istmul(mul): continue
        if m.ruf(m.d(q.teile[0][1])) not in FM: continue
        L=blaetter(q.teile[0][1])
        if L is None: Z['fremd']+=1;continue
        a,b=mul.werte();LS=set(L)
        if LS<={a,b}: Z['einfach']+=1;continue               # min(|a|,|b|): schon normale Form (fminform)
        A,B=erklaert(a,LS),erklaert(b,LS)
        if A is None or B is None or (A|B)!=LS: Z['unklar']+=1;continue
        grenze=q.teile[1][1];x,z=kette(a,LS,w) if not normal(a) else a,kette(b,LS,w) if not normal(b) else b
        n=vor[id(e)];neu=y if (x,z)==(a,b) else baue(n,BIN,[('t',x),('v',z)]+mul.teile[2:],mul.typ);c=bedingung(n,(x,z));e.teile=[('t',w),('v',neu),('t',c)];e.neu=True;Z['ketten']+=1
    if Z['ketten']:
        R=[]
        for e in m.ein: R+=vor.get(id(e),[]);R.append(e);R+=nach.get(id(e),[])
        m.ein=R;import irknapp;Z['tot']+=irknapp.putze(m)
    return Z
