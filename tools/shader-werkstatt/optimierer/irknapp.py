# SPDX-License-Identifier: GPL-3.0-or-later
"""irknapp.py: gleiche Rechnung in kuerzerer Maschinenform. Letzter Schritt der Kette (hinter exakt, need, zaun, konst, sprung).
Apples Uebersetzer macht aus  isnan(r) ? 0 : r  zwei bis drei Befehle, aus  r <= unendlich ? r : 0  einen. Beides ist fuer JEDEN Wert gleich (auch NaN, unendlich, -0, winzig).
Schreibt man "unendlich" als feste Zahl, macht der Uebersetzer daraus wieder isnan. Darum kommt sie aus den obersten 8 Bit einer Pufferadresse: die sind auf Apples GPU immer 0
(Adressen haben weit weniger als 56 Bit), das weiss der Uebersetzer aber nicht. Kostet ein Festregister und zwei Befehle im Vorabprogramm.
  nan   select(isnan(x), A, B)              -> select(x <= INF, B, A)
  null  select(|x| < kleinste Zahl, A, B)   -> select(x == 0, A, B)            (die GPU zaehlt winzige Zahlen beim Vergleich als 0, gemessen: klein/nulltest)
  eins  select(|x| < kleinste Zahl, Bits(x) & Vorzeichen, Bits(x)) -> Bits(x * 1)     (die GPU macht winzige Zahlen beim Malnehmen zu 0 mit Vorzeichen; NaN bleibt NaN)"""
import collections,struct
from irlocker import Ein,CMP,SEL,CAST,BIN,CALL,UNOP
import bitstrom as bs
INF=0x7f800000;MIN=0x00800000
def typnr(m,q):
    t=next((i for i,x in enumerate(m.typen) if x[0]==q[0] and list(x[1])==list(q[1])),None);return t
def zahl(m,typ,w):
    """Nummer einer ganzen Zahl als Konstante (vorhanden oder neu)"""
    for v,k in m.konst.items():
        if m.wt[v][1]==typ and k==(7,w): return v
    m.wt.append(('konst',typ));v=len(m.wt)-1;m.konst[v]=(7,w);m.__dict__.setdefault('neukonst',[]).append((v,typ,4,[w<<1 if w>=0 else (-w)<<1|1]));return v
def undurchsichtig(m,bits,N,arg=None):
    """legt am Anfang des Shaders  Zahl | (Pufferadresse >> 56)  an; N = Liste der neuen Anweisungen"""
    if 'adr' not in m.__dict__:
        a=next((i for i,w in enumerate(m.wt) if w[0]=='arg' and m.typen[w[1]][0]==8 and m.typen[w[1]][1][1] in(1,2)),None) if arg is None else arg;i64=typnr(m,(7,[64]));i32=m.i32[0] if m.i32 else None
        if a is None or i64 is None or i32 is None: m.adr=None
        else:
            c56=zahl(m,i64,56)
            def neu(code,teile,typ): e=Ein(code,teile,typ=typ);e.wert=len(m.wt);m.wt.append(('ein',typ));m.defs[e.wert]=e;N.append(e);return e.wert
            p=neu(CAST,[('t',a),('x',i64),('x',9)],i64);h=neu(BIN,[('t',p),('v',c56),('x',8)],i64);m.adr=neu(CAST,[('t',h),('x',i32),('x',0)],i32)
    if m.adr is None: return None
    g=m.__dict__.setdefault('undurch',{})
    if bits in g: return g[bits]
    f=m.f32[0]
    def neu(code,teile,typ): e=Ein(code,teile,typ=typ);e.wert=len(m.wt);m.wt.append(('ein',typ));m.defs[e.wert]=e;N.append(e);return e.wert
    o=neu(BIN,[('t',m.adr),('v',zahl(m,m.i32[0],bits)),('x',11)],m.i32[0]);g[bits]=neu(CAST,[('t',o),('x',f),('x',11)],f);return g[bits]
def setze_ein(m,N,V):
    """neue Anweisungen einbauen: N an den Anfang (hinter schon frueher dort eingebaute), V je vor seine Anweisung"""
    alt=m.__dict__.setdefault('kopf',set());R=[];fertig=not N
    for e in m.ein:
        if not fertig and id(e) not in alt: R+=N;fertig=True
        R+=V.get(id(e),[]);R.append(e)
    alt.update(id(e) for e in N);m.__dict__.setdefault('kopfliste',[]).extend(N);m.ein=R
def nan_von(m,c):
    """x, wenn c = isnan(x) mit x als einfacher Kommazahl, dazu ob verneint"""
    e=m.d(c)
    if e is None or e.code!=CMP or e.teile[2][1] not in(7,8): return None
    a,b=e.teile[0][1],e.teile[1][1]
    if m.wt[a][1] not in m.f32: return None
    def fest(v): k=m.konst.get(v);return k is not None and (k[1]&0x7fffffff)<=INF
    x=a if a==b or fest(b) else b if fest(a) else None
    return None if x is None else (x,e.teile[2][1]==7)
def klein_von(m,c):
    """x, wenn c = |x| < kleinste normale Zahl"""
    e=m.d(c)
    if e is None or e.code!=CMP or e.teile[2][1]!=4 or m.konst.get(e.teile[1][1])!=(3,MIN): return None
    f=m.d(e.teile[0][1])
    return m.args(f)[0] if f is not None and m.ruf(f) in('air.fast_fabs.f32','air.fabs.f32') else None
def knapp(m,was=('nan',)):
    Z=collections.Counter();N=[];V=collections.defaultdict(list);inf=None
    if m.i1 is None or not m.f32: return Z
    null=next((v for v,k in m.konst.items() if k==(3,0) and m.wt[v][1] in m.f32),None)
    def davor(e,code,teile,typ): q=Ein(code,teile,typ=typ);q.wert=len(m.wt);m.wt.append(('ein',typ));m.defs[q.wert]=q;V[id(e)].append(q);return q.wert
    minus=next((v for v,k in m.konst.items() if k==(3,1<<31) and m.wt[v][1] in m.f32),null)
    def ohne_vorzeichen(x):
        while 1:
            d=m.d(x)
            if d is not None and d.code==UNOP: x=d.teile[0][1]
            elif m.ruf(d) in('air.fast_fabs.f32','air.fabs.f32'): x=m.args(d)[0]
            else: return x
    wurzel=lambda x: m.ruf(m.d(x)) in('air.fast_rsqrt.f32','air.rsqrt.f32')          # |rsqrt(-0)| < winzig ist auf dem M5 wahr (der Uebersetzer streicht dort den Betrag): unveraendert lassen
    if 'eins' in was:                                        # |x| winzig ? Vorzeichen(x) : x   ->  x * 1   (die GPU macht beim Malnehmen aus winzigen Zahlen 0 mit Vorzeichen; NaN bleibt NaN)
        eins=None;NUTZ=collections.defaultdict(list)
        for e in m.ein:
            for v in e.werte(): NUTZ[v].append(e)
        KOPIE=('air.fast_fabs.f32','air.fabs.f32')
        def rechnet(v,t=0):                                  # v kommt sicher aus einer Rechnung (dann ist eine Nicht-Zahl schon in Apples Einheitsform) oder ist fest
            if v in m.konst: return True
            d=m.d(v)
            if d is None or t>12: return False
            if d.code==BIN: return m.wt[v][1] in m.f32
            if d.code==CALL: n=m.ruf(d);return m.wt[v][1] in m.f32 and n is not None and n.startswith('air.') and not any(q in n for q in('fabs','load','shuffle','broadcast','select')) and ('.f32' in n) and all(m.wt[a][1] in m.f32 for a in m.args(d))
            if d.code==SEL: return rechnet(d.teile[0][1],t+1) and rechnet(d.teile[1][1],t+1)
            if d.code==CAST and d.teile[-1][1]==11: return rechnet(d.teile[0][1],t+1)
            return False
        def rechenziel(v,t=0):                               # der Wert geht nur in Kommarechnungen und Vergleiche (dort ist jede Nicht-Zahl gleich)
            if t>6: return False
            for q in NUTZ.get(v,()):
                if q.code==BIN and m.wt[q.wert][1] in m.f32 or q.code==CMP and q.teile[2][1]<16: continue
                if q.code==CAST and q.teile[-1][1]==11 and rechenziel(q.wert,t+1): continue
                if q.code==CALL and m.ruf(q) is not None and '.f32' in m.ruf(q) and not any(k in m.ruf(q) for k in('fabs','shuffle','broadcast','sample','read','write','store')): continue
                return False
            return True
        def vorz(v,x):                                       # v = Bits(x) & 0x80000000 ?
            d=m.d(v)
            if d is None or d.code!=BIN or d.teile[2][1]!=10: return False
            a,b=d.teile[0][1],d.teile[1][1];ist=lambda k: m.konst.get(k) is not None and m.konst[k][1]&0xffffffff==0x80000000
            q=a if ist(b) else b if ist(a) else None
            return q is not None and (m.bits(q)==x or m.bits(x)==q)
        for e in m.ein:
            if e.code!=SEL: continue
            x=klein_von(m,e.teile[2][1])
            if x is None: continue
            A,B=e.teile[0][1],e.teile[1][1];ganz=e.typ in m.i32
            if ganz: ok=(m.bits(B)==x or m.bits(x)==B) and vorz(A,x)
            else: ok=e.typ in m.f32 and B==x and m.bits(A) is not None and vorz(m.bits(A),x)
            if not ok or wurzel(ohne_vorzeichen(x)): continue
            if not rechnet(x) and not rechenziel(e.wert): Z['eins_nicht_sicher']+=1;continue   # sonst koennten Bits einer Nicht-Zahl verloren gehen (Ganzzahl, die als Kommazahl herumgereicht wird)
            Z['eins_rechnet' if rechnet(x) else 'eins_ziel']+=1
            if eins is None: eins=undurchsichtig(m,0x3f800000,N)
            if eins is None: Z['kein_zeiger']+=1;break
            if ganz: p=davor(e,BIN,[('t',x),('v',eins),('x',2)],m.f32[0]);i=e.typ;e.code=CAST;e.teile=[('t',p),('x',i),('x',11)]
            else: e.code=BIN;e.teile=[('t',x),('v',eins),('x',2)]
            e.neu=True;Z['eins']+=1
    if 'null' in was and null is not None:
        for e in m.ein:                                      # Vergleiche mit der kleinsten Zahl -> Vergleiche mit 0 (die GPU zaehlt winzige Zahlen beim Vergleich als 0)
            if e.code!=CMP or m.konst.get(e.teile[1][1]) not in((3,MIN),(3,MIN|1<<31)): continue
            p=e.teile[2][1];plus=m.konst[e.teile[1][1]][1]==MIN;x=e.teile[0][1];f=m.d(x);n=m.ruf(f)
            if plus and p==4 and n in('air.fast_fabs.f32','air.fabs.f32'):
                x=ohne_vorzeichen(x)
                if not wurzel(x) and x not in m.konst: e.teile=[('t',x),('v',null),('x',1)];e.neu=True;Z['null']+=1
            elif plus and p==4 and n in('air.fast_fmin.f32','air.fmin.f32') and all(m.ruf(m.d(q)) in('air.fast_fabs.f32','air.fabs.f32') for q in m.args(f)):
                a,b=[ohne_vorzeichen(q) for q in m.args(f)]
                if wurzel(a) or wurzel(b) or a in m.konst or b in m.konst: continue
                o1=davor(e,CMP,[('t',a),('v',null),('x',1)],m.i1);o2=davor(e,CMP,[('t',b),('v',null),('x',1)],m.i1);e.code=BIN;e.teile=[('t',o1),('v',o2),('x',11)];e.neu=True;Z['null2']+=1
            elif plus and p in(3,4) and not wurzel(x): e.teile=[('t',x),('v',null),('x',2 if p==3 else 5)];e.neu=True;Z['ab_null']+=1      # x >= MIN  <=>  x > 0 ;  x < MIN  <=>  x <= 0
            elif not plus and p in(5,2) and not wurzel(x): e.teile=[('t',x),('v',null),('x',4 if p==5 else 3)];e.neu=True;Z['ab_null']+=1  # x <= -MIN <=> x < 0 ;  x > -MIN <=> x >= 0
    for e in m.ein:
        if e.code!=SEL: continue
        c=e.teile[2][1]
        if 'nan' in was:
            q=nan_von(m,c)
            if q:
                if inf is None: inf=undurchsichtig(m,INF,N)
                if inf is None: Z['kein_zeiger']+=1;return Z
                o=davor(e,CMP,[('t',q[0]),('v',inf),('x',5)],m.i1);A,B=e.teile[0][1],e.teile[1][1]
                if not q[1]: A,B=B,A
                e.teile=[('t',A),('v',B),('t',o)];e.neu=True;Z['nan']+=1;continue
    if N or V: setze_ein(m,N,V);Z['tot']+=putze(m)
    return Z
def teile(m,flaggen=80,mit=('1/x',)):
    """1/x streng gerundet (Apple braucht rund 12 Befehle) -> Schaetzwert der GPU und ein Schritt mit fma (4 Befehle). Fuer alle 2^32 Eingaben streng gerundet, auf dem M5 durchgezaehlt gegen den Hauptprozessor (klein/cpupruef, 23.12.; der Schaetzwert allein weicht bei 10 % der Eingaben um 1 letzte Stelle ab).
       Achtung beim Nachpruefen: steht strenges und schnelles 1/x im selben Kernel, legt der Uebersetzer beide zusammen und der Vergleich ist wertlos (so in klein/allepruef).
       r = schnell(1/x);  e = fma(-x, r, 1);  s = fma(r, e, r);  Ergebnis = s <= INF ? s : r     (x = 0, unendlich, NaN: s waere NaN, dann gilt r)"""
    Z=collections.Counter();N=[];V=collections.defaultdict(list);inf=None;ersatz={}
    vorlage=next((e for e in m.ein if m.ruf(e)=='air.fma.f32'),None)
    if vorlage is None or m.i1 is None: return Z
    i=next(i for i,t in enumerate(vorlage.teile) if t[0]=='t');kopf=[vorlage.teile[0],('x',vorlage.teile[1][1]&~(1<<17)),vorlage.teile[i-1],vorlage.teile[i]]
    for e in m.ein:
        if e.code!=BIN or e.typ not in m.f32 or e.teile[2][1]!=4 or (len(e.teile)>3 and e.teile[3][1]): continue
        eins,x=e.teile[0][1],e.teile[1][1]
        if m.konst.get(eins)!=(3,0x3f800000): Z['andere']+=1;continue
        if x in m.konst: continue
        if inf is None: inf=undurchsichtig(m,INF,N)
        if inf is None: Z['kein_zeiger']+=1;return Z
        f=e.typ
        def neu(code,teile,typ): q=Ein(code,teile,typ=typ);q.wert=len(m.wt);m.wt.append(('ein',typ));m.defs[q.wert]=q;V[id(e)].append(q);return q.wert
        r=neu(BIN,[('t',eins),('v',x),('x',4),('x',flaggen)],f);n=neu(UNOP,[('t',x),('x',0)],f);k=neu(CALL,kopf+[('v',n),('v',r),('v',eins)],f);g=neu(CALL,kopf+[('v',r),('v',k),('v',r)],f);o=neu(CMP,[('t',g),('v',inf),('x',5)],m.i1)
        e.code=SEL;e.teile=[('t',g),('v',r),('t',o)];e.neu=True;Z['kehrwert']+=1
    if V: setze_ein(m,N,V)
    return Z
def putze(m):
    """nicht mehr gebrauchte Vergleiche und Umdeutungen weg"""
    n=0
    while 1:
        U=set()
        for e in m.ein: U.update(e.werte())
        w={id(e) for e in m.ein if e.wert is not None and e.wert not in U and (e.code in(CMP,CAST,BIN,SEL) or m.ruf(e) in('air.fast_fabs.f32','air.fabs.f32','air.fast_fmin.f32'))}
        if not w: return n
        n+=len(w);m.ein=[e for e in m.ein if id(e) not in w]
