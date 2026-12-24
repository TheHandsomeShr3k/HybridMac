# SPDX-License-Identifier: GPL-3.0-or-later
"""irexakt.py: die Regel "exakt" fuer den Shader-Umbau (loest schutz, minmax und null aus irlocker.py ab), wahlweise dazu "verschmelzen".

Zusage von "exakt": Jede gueltige Zahl, die den Shader verlaesst oder ihn steuert, bleibt Bit fuer Bit gleich, auch das Vorzeichen einer Null und
winzige Zahlen. Einzige Abweichung: War ein Faktor schon vorher ungueltig (NaN, keine Marke), kann statt NaN eine 0 weiterlaufen.

Drei Muster des Uebersetzers werden ersetzt (Quelle: emit/lower.rs, legacy_mul, max_min, ftz):
  P  Produkt mit Schutz    select(|a|<MIN oder |b|<MIN, 0, a*b)      ->  a*b, danach NaN zu 0
     - fester Faktor (normal, endlich) oder a*a: Pruefung entfaellt ganz (0 mal C kann nicht NaN werden)
     - fester Faktor 0 oder winzig: Ergebnis ist immer 0
     - Pruefung entfaellt auch, wenn jeder Verbraucher NaN genau wie 0 behandelt (saturate, max mit Konstante ab 0, Umwandlung in ganze Zahl, ...)
     - kommt es spaeter auf das Vorzeichen einer Null an, wird statt a*b  fma(a,b,+0) gerechnet: das ergibt +0 wie bisher
     - kann ein Faktor eine absichtliche NaN-Marke sein, bleibt der alte Schutz an dieser Stelle stehen
  M  max/min mit Sonderfall "beide 0"   -> nur max/min, ausser das Vorzeichen der Null oder eine winzige Zahl waere spaeter sichtbar
  F  winzige Zahl zu 0                  -> entfaellt, ausser die winzige Zahl waere spaeter sichtbar (jede Rechnung der GPU liest sie ohnehin als 0)

Welche GPU-Befehle Nullvorzeichen (V) und winzige Zahlen (W) unterscheiden, ist auf dem M5 Pro mit je 2 Mio. Wertepaaren gemessen (belege/exakt/grenz.mm).
Alles nicht Gemessene, jedes Speichern, Schreiben und jede Bitrechnung gilt als "sichtbar"; dort bleibt die alte Form. ODER und XOR setzen Bits aus zwei
Werten zusammen, daraus kann das Vorzeichen einer echten Zahl werden: ebenfalls sichtbar (Ausnahme: das ODER im Muster M selbst).

"verschmelzen" (nur reine Bild-Rechenshader): a*b+c darf zu einem Befehl werden, 1/x genaehert. Das aendert letzte Stellen. Ausgenommen sind alle Stellen
aus irlocker.heikel (vor Wurzel und Logarithmus ohne Untergrenze, vor dem Runden auf ganze Zahlen, a*b +- c*d)."""
import re,sys,collections,math,struct
from pathlib import Path
import irbau as ib,bitstrom as bs
from irlocker import Modul as _Modul,Ein,schreibe,heikel,schreibt_puffer,MIN,BIN,CAST,GEP,SEL,EXE,INE,SHU,CMP,RET,BR,SWI,PHI,LOAD,STORE,CALL,EXV,INV,UNOP
WELTEN=True;V,W=1,2;B32=0xffffffff;INF=0x7f800000;FREEZE=58;MINUS_EINS=True;PHASE=True;KEHR=False   # KEHR: rsqrt(-0) behaelt den alten Schutz (alt 0). Ohne: -unendlich mal b wie auf der Konsole, 0 mal unendlich weiter 0
# Aufrufe ohne "fast_": was ein anderes Nullvorzeichen (V) oder eine winzige Zahl statt 0 (W) am Eingang mit dem Ausgang macht. Fehlt ein Name: sichtbar.
#   gemessen gleich fuer V und W: saturate, exp2, log2, cos, fract, clamp mit Untergrenze ab 0, Texturkoordinaten (reine Zahlenwerte)
#   gemessen gleich fuer W, gibt V weiter: sqrt, floor, ceil, trunc, rint, fma          gibt V und W weiter: fabs (nur W), min, max, sin
STUMM=re.compile(r'air\.(fast_)?(saturate|exp2|log2|cos|fract)\.f32$|air\.(sample|gather)_|air\.calculate_(un)?clamped_lod')
NUR_V=re.compile(r'air\.(fast_)?(sqrt|floor|ceil|trunc|rint)\.f32$')
class Modul(_Modul):
    def _konst(m,B):
        n=len(m.wt);super()._konst(B);ty=None
        for t in B.teile:                                    # Vektoren und Tabellen mit NaN darin
            if not isinstance(t,bs.Satz): continue
            if t.code==1: ty=t.ops[0];continue
            q=m.typen[ty]
            if t.code==22 and q[0] in(11,12) and q[1][1] in m.f32 and any((x&0x7fffffff)>INF for x in t.ops): m.nanvek.add(n)
            elif t.code==7: m.sammel[n]=list(t.ops)
            n+=1
    def _lies(m,t,n):
        e=super()._lies(t,n)                                 # irlocker haelt 10 fuer Vektor; 10 ist half, 12 ist Vektor
        if e.code==CMP and m.typen[m._t(e.teile[0])][0]==12: e.typ=-1
        elif e.code==SHU: k=m.typen[m._t(e.teile[2])][1][0];q=m.typen[m._t(e.teile[0])][1][1];e.typ=next((j for j,x in enumerate(m.typen) if x[0]==12 and x[1][:2]==[k,q]),-1)
        return e
    fminform=False
    def klein(m,c):
        e=m.d(c)
        if m.fminform and e is not None and e.code==CMP and e.teile[2][1]==4 and m.konst.get(e.teile[1][1])==(3,MIN):
            f=m.d(e.teile[0][1])
            if m.ruf(f)=='air.fast_fmin.f32':
                A=[m.d(x) for x in m.args(f)]
                if all(m.ruf(q)=='air.fast_fabs.f32' for q in A): return [m.args(q)[0] for q in A]
        return super().klein(c)
    def __init__(m,bc): m.nanvek=set();m.sammel={};super().__init__(bc)
def F(b): return struct.unpack('<f',struct.pack('<I',b&B32))[0]
def nan_bits(q): return q is not None and q[0] in(3,7) and (q[1]&0x7fffffff)>INF and (q[0]==3 or -(1<<31)<=q[1]<1<<32)
def raum(m,v):
    """Adressraum eines Zeigers: 1 Puffer, 2 Konstanten, 3 Gruppenspeicher, 0 lokal, -1 unbekannt"""
    q=m.wt[v];e=m.d(v)
    if q[0]=='global': return 3
    if e is not None and e.code==GEP: return raum(m,e.teile[2][1])
    if e is not None and e.code==19: return 0
    if e is not None and e.code==CAST and e.teile[2][1]==11: return raum(m,e.teile[0][1])
    if q[1] is not None and q[1]>=0 and m.typen[q[1]][0]==8: return m.typen[q[1]][1][1]
    return -1
class Umbau:
    def __init__(u,m):
        u.m=m;u.F32=set(m.f32);u.k=m.konst.get;u.nutz={};u.Z=collections.Counter()
        for e in m.ein:
            for v in e.werte(): u.nutz.setdefault(v,[]).append(e)
        u.pos={id(e):i for i,e in enumerate(m.ein)}
        u.f0=next((v for v,q in m.konst.items() if q==(3,0)),None);u.f=m.f32[0] if m.f32 else None
        u.stellen();u.empfindlich();u.marken();u.rechen_nan()
    # ---- Hilfen
    def betrag(u,v): q=u.k(v);return q[1]&0x7fffffff if q is not None else None
    def normal(u,v): b=u.betrag(v);return b is not None and MIN<=b<INF
    def plus(u,v,null=True): q=u.k(v);return q is not None and q[0]==3 and not q[1]>>31 and (null or q[1]!=0) and q[1]<=INF
    def gleichbits(u,i,f):
        """Ist die ganze Zahl i das Bitmuster der Kommazahl f?"""
        m=u.m
        if m.bits(i)==f and f is not None or m.bits(f)==i: return True
        a,b=u.k(i),u.k(f);return a is not None and b is not None and a[1]&B32==b[1]&B32
    # ---- 1. Muster finden
    def stellen(u):
        m=u.m;u.P={};u.M={};u.S={};u.G={};u.N={};u.innen=set();oder={}     # innen: Hilfswerte der Muster
        for e in m.ein:
            if e.code!=SEL: continue
            w,x,c=[t[1] for t in e.teile[:3]];q=m.d(c)
            if q is not None and q.code==CMP and e.typ in u.F32 and q.teile[0][1]==w and u.k(w) is None:                    # G: x >= kleinste Zahl ? x : +0   (und x <= -kleinste Zahl ? x : -0)
                g=(q.teile[2][1],u.k(q.teile[1][1]),u.k(x))
                if g in((3,(3,MIN),(3,0)),(2,(3,0),(3,0))): u.G[e.wert]=(e,w,True);continue
                if g in((5,(3,MIN|1<<31),(3,1<<31)),(4,(3,1<<31),(3,1<<31))): u.G[e.wert]=(e,w,False);continue
            if q is not None and q.code==CMP and q.teile[2][1]==32 and m.null(q.teile[1][1]) and e.typ in m.i32:            # N: Betrag(x)==0 ? Vorzeichen aus den Eingaben : x   (Bits)
                b=m.d(q.teile[0][1])
                if m.bin_(b,10) and x in b.werte() and any(u.k(t) is not None and u.k(t)[1]&B32==0x7fffffff for t in b.werte()): u.N[e.wert]=(e,x);continue
            z=m.klein(c)
            if not z or any(isinstance(q,tuple) for q in z): continue
            zs=set(z);y=m.d(x)
            if m.null(w):                                    # P: 0 oder a*b
                mul=y;ueber=None
                if not m.istmul(y): b=m.bits(x);mul=m.d(b) if b is not None else None;ueber=y
                if m.istmul(mul) and u.deckt(zs,mul): u.P[e.wert]=(e,mul,ueber,None);u.innen|={mul.wert,x};continue
            elif u.k(w) is not None and y is not None and y.code==BIN and y.teile[2][1] in(0,1) and y.typ in u.F32:      # P: C oder C +- a*b
                a,b=y.werte();q=b if a==w else a if b==w else None
                if q is not None and m.istmul(m.d(q)) and u.deckt(zs,m.d(q)) and not(y.teile[2][1]==1 and b==w) and u.normal(w): u.P[e.wert]=(e,m.d(q),None,y);u.innen|={q,x};continue
            if len(z)!=1: continue
            z0=z[0];wb=m.bits(w)
            if m.ruf(y) in('air.fast_fmax.f32','air.fast_fmin.f32') and wb is not None:                                   # M: beide 0 -> Bits verknuepft, sonst max/min
                a,b=m.args(y);o,s=m.d(m.bits(z0)) if m.bits(z0) is not None else None,m.d(wb);mx='fmax' in m.ruf(y)
                paar=lambda q:(u.gleichbits(q[0],a) and u.gleichbits(q[1],b)) or (u.gleichbits(q[0],b) and u.gleichbits(q[1],a))
                if m.bin_(o,11) and m.bin_(s,10 if mx else 11) and paar(o.werte()) and paar(s.werte()):
                    u.M[e.wert]=(e,y,a,b,mx);u.innen|={y.wert,z0,o.wert,s.wert,wb};oder.setdefault(o.wert,set()).add(e.wert);oder.setdefault(s.wert,set()).add(e.wert);continue
            s=m.d(wb) if wb is not None else m.d(w)          # F: |x| winzig -> nur das Vorzeichen
            if m.bin_(s,10) and any(u.k(t) is not None and u.k(t)[1]&B32==0x80000000 for t in s.werte()):
                q=next(t for t in s.werte() if not(u.k(t) is not None and u.k(t)[1]&B32==0x80000000))
                if (wb is None and u.gleichbits(x,z0) and (q==x or u.gleichbits(q,z0))) or (wb is not None and x==z0 and u.gleichbits(q,z0)): u.S[e.wert]=(e,x,q);u.innen|={s.wert,w}
        def nur_muster(v,n=0):
            """Wird dieses ODER nur innerhalb eines Musters M gelesen (Pruefung "beide winzig" und Vorzeichen fuer min)?"""
            for e in u.nutz.get(v,[]):
                if e.code==CAST and e.teile[2][1]==11 or m.ruf(e)=='air.fast_fabs.f32':
                    if n>3 or not nur_muster(e.wert,n+1): return False
                elif e.code==CMP and m.klein(e.wert) is not None: pass
                elif e.code==SEL and e.wert in u.M and e.teile[0][1]==v: pass
                else: return False
            return True
        u.oder={v for v in oder if m.d(v).teile[2][1]==11 and nur_muster(v)}
    def deckt(u,zs,mul):
        """Geprueft sein muessen alle Faktoren, die keine Konstante sind; sonst hat das Original dort eine andere Bedeutung."""
        a,b=mul.werte();return zs<={a,b} and all(f in zs or u.normal(f) for f in(a,b))
    def kommazahl(u,v):
        t=u.m.wt[v][1];q=u.m.typen[t] if t is not None and t>=0 else (0,);return t in u.F32 or (q[0]==12 and q[1][1] in u.F32)
    def vorzeichentausch(u,e): return any(u.k(v) is not None and u.k(v)[1]&B32==0x80000000 for v in e.werte())
    def einzel(u,e,x):
        """Die Bedingung |x| < winzig allein, aus dem ODER der alten Pruefung"""
        m=u.m;st=[e.teile[2][1]]
        while st:
            c=st.pop();z=m.klein(c)
            if z==[x]: return c
            if z and len(z)>1: st+=m.d(c).werte()
    def dieselbe_breite(u,e):
        """Umdeutung zwischen f32 und i32 (auch als Vektor gleicher Laenge)? Sonst laegen Vorzeichen und winzige Zahlen an anderer Stelle."""
        m=u.m;g=[]
        for t in(m._t(e.teile[0]),e.typ):
            q=m.typen[t] if t is not None and t>=0 else (0,);n=1
            if q[0]==12: n=q[1][0];q=m.typen[q[1][1]]
            g.append(n if q[0]==3 or (q[0]==7 and q[1]==[32]) else -1)
        return g[0]==g[1]!=-1
    # ---- 2. Wo waere ein anderes Nullvorzeichen (V) oder eine winzige Zahl (W) sichtbar?
    def empfindlich(u):
        m=u.m;S=u.sicht={};L=[];k=u.k
        def mark(v,b):
            if b and k(v) is None and S.get(v,0)|b!=S.get(v,0): S[v]=S.get(v,0)|b;L.append(v)
        def alle(e,b):
            for v in e.werte(): mark(v,b)
        def weiter(e,b):
            """e liefert einen Wert, dessen Merkmale b sichtbar sind: Welche Eingaben muessen dafuer stimmen?"""
            c=e.code;T=e.teile;x=e.wert
            if x in u.P: return                              # Schutzstelle: jeder winzige Faktor und jede Null ergibt dieselbe +0
            if x in u.M:                                     # max(x, C>=0) und min(x, C<0) hoeren bei C auf
                _,_,p,q,mx=u.M[x]
                for f,g in((p,q),(q,p)):
                    if k(g) is not None and ((mx and u.plus(g)) or (not mx and u.normal(g) and k(g)[1]>>31&1)): return
                mark(p,b);mark(q,b);mark(T[0][1],b);return
            if x in u.S: mark(u.S[x][1],b&V);mark(u.S[x][2],b&V);return
            if x in u.G: return
            if c==BIN:
                o=T[2][1];p,q=T[0][1],T[1][1]
                if e.typ in u.F32:
                    if o in(0,1,2): mark(p,b&V);mark(q,b&V)
                    elif o==4: mark(p,b&V)
                elif o==10 or (o==11 and x in u.oder) or (o==12 and u.vorzeichentausch(e)):      # sonst schon als sichtbar gemeldet
                    for f,g in((p,q),(q,p)):
                        s=k(g);z=b
                        if s is not None and o==10: z=b&((V if s[1]&0x80000000 else 0)|(W if s[1]&0x7fffff else 0))
                        mark(f,z)
            elif c==SEL: mark(T[0][1],b);mark(T[1][1],b)
            elif c in(PHI,UNOP,SHU,INV,EXV,FREEZE): alle(e,b)
            elif c==INE: mark(T[0][1],b);mark(T[1][1],b)
            elif c==EXE: mark(T[0][1],b)
            elif c==CAST: o=T[2][1];mark(T[0][1],b if o in(8,12) or (o==11 and u.dieselbe_breite(e)) else b&V if o==7 else 0)
            elif c==CALL:
                n=m.ruf(e);A=m.args(e)
                if STUMM.match(n): return
                if NUR_V.match(n): mark(A[0],b&V)
                elif n=='air.fma.f32':
                    if not(u.normal(A[2]) or k(A[2])==(3,0)): mark(A[0],b&V);mark(A[1],b&V)
                    mark(A[2],b&V)
                elif re.match(r'air\.(fast_)?fabs\.f32$',n): mark(A[0],b&W)
                elif re.match(r'air\.(fast_)?f(max|min)\.f32$',n):
                    mx='fmax' in n
                    for f,g in((A[0],A[1]),(A[1],A[0])):
                        if mx and k(g)==(3,0): return      # max(x,+0) gibt fuer -0 und winzige Zahlen +0 (gemessen, beide Reihenfolgen)
                        if k(g) is not None and ((mx and u.normal(g) and u.plus(g)) or (not mx and u.normal(g) and k(g)[1]>>31&1)): return
                    if b: mark(A[0],V|W);mark(A[1],V|W)         # welcher von zwei Nullwerten gewaehlt wird, haengt an beiden
                elif re.match(r'air\.(fast_)?sin\.f32$',n) or n.startswith('air.convert.f.f32.f.f16'): mark(A[0],b)
                elif re.match(r'air\.(fast_)?clamp\.f32$',n): mark(A[0],0 if u.normal(A[1]) and u.plus(A[1]) else V|W if b else 0)
                # alle uebrigen Aufrufe haben ihre Eingaben schon als sichtbar gemeldet
        rechnet=re.compile(r'air\.(fast_)?(sqrt|floor|ceil|trunc|rint|fabs|fmax|fmin|sin|clamp)\.f32$|air\.fma\.f32$|air\.convert\.f\.f32\.f\.f16')
        for e in m.ein:                                      # Stellen, an denen immer alles sichtbar ist
            c=e.code;T=e.teile
            if c==BIN:
                o=T[2][1]
                if e.typ in u.F32:
                    if o==4: mark(T[1][1],V)                 # 1/+0 und 1/-0
                    elif o not in(0,1,2): alle(e,V|W)
                elif not(o==10 or (o==11 and e.wert in u.oder) or (o==12 and u.vorzeichentausch(e))): alle(e,V|W)
            elif c==CMP:
                if T[2][1]>=32: mark(T[0][1],V|W);mark(T[1][1],V|W)
            elif c==CAST:
                if T[2][1] not in(3,4,7,8,11,12) or (T[2][1]==11 and not u.dieselbe_breite(e)): mark(T[0][1],V|W)
            elif c==CALL:
                n=m.ruf(e)
                if re.match(r'air\.(fast_)?rsqrt\.f32$',n): mark(m.args(e)[0],V)
                elif STUMM.match(n):                         # nur die Koordinaten sind unempfindlich; ganze Zahlen (Ebene, Versatz) und Vergleichswerte nicht
                    for v in m.args(e):
                        if '_compare' in n or not u.kommazahl(v): mark(v,V|W)
                elif not rechnet.match(n): alle(e,V|W)
            elif c==INE: mark(T[2][1],V|W)
            elif c==EXE: mark(T[1][1],V|W)
            elif c in(SEL,PHI,UNOP,SHU,INV,EXV,FREEZE,BR): pass
            else: alle(e,V|W)                                # Speichern, Adressen, Rueckgabe, Sprungtabellen, Zaehler ...
        while L: v=L.pop();e=m.d(v);e is not None and weiter(e,S[v])
    # ---- 3. Welche Werte koennen eine absichtliche NaN-Marke tragen?
    def marken(u):
        m=u.m;K={v for v,q in m.konst.items() if q[0]==3 and nan_bits(q)}|{v for v,q in m.konst.items() if q[0]==7 and q[1]&B32 in(0x7fc00000,0xffc00000)}|m.nanvek
        roh={v for v,q in m.konst.items() if q[0]==7 and q[1]&B32==B32} if MINUS_EINS else set()       # -1: nur, wenn sie als Kommazahl gelesen wird
        for _ in range(3): K|={v for v,o in m.sammel.items() if any(x in K for x in o)}
        u.marke=S=set(K);L=[(v,1) for v in K]+[(v,0) for v in roh];R=set(roh);laden={}
        for e in m.ein:
            if e.code==LOAD: laden.setdefault(raum(m,e.teile[0][1]),[]).append(e.wert)
        her=u.her={}                                         # nur zum Nachsehen: von welchem Wert kam die Marke?
        def rein(w,art):
            if w is None: return
            if art and w not in S: S.add(w);L.append((w,1));her[w]=v
            elif not art and w not in R and w not in S: R.add(w);L.append((w,0));her.setdefault(w,v)
        while L:
            v,art=L.pop()
            for e in u.nutz.get(v,[]):
                c=e.code;T=e.teile
                if c==SEL:
                    if v in(T[0][1],T[1][1]): rein(e.wert,art)
                elif c in(PHI,INE,EXE,SHU,EXV,INV,FREEZE): rein(e.wert,art)
                elif c==CAST:
                    if T[2][1]==11: rein(e.wert,1 if e.typ in u.F32 or (e.typ>=0 and m.typen[e.typ][0]==12 and m.typen[e.typ][1][1] in u.F32) else art)
                    elif art and T[2][1] in(7,8): rein(e.wert,1)
                elif c==STORE and v!=T[0][1]:
                    r=raum(m,T[0][1])
                    for q in laden.get(r,[])+(laden.get(-1,[]) if r>=0 else sum(laden.values(),[])): rein(q,art)
                elif not art: continue
                elif c in(BIN,UNOP): rein(e.wert,1)
                elif c==CALL and e.wert is not None and not re.match(r'air\.(fast_)?(saturate|clamp)\.|air\.(sample|gather|read)_|air\.convert\.[su]\.',m.ruf(e)):
                    A=m.args(e)
                    if re.match(r'air\.(fast_)?f(max|min)\.',m.ruf(e)) and any(u.k(x) is not None and not nan_bits(u.k(x)) for x in A): continue   # max(NaN, C) = C
                    rein(e.wert,1)
    # ---- 3b. Welche Werte koennen eine im Shader selbst berechnete NaN tragen (Wurzel oder Logarithmus aus einem Wert unter 0)?
    def nie_unter_null(u,v,t=0):
        """nachweisbar nie unter 0 (NaN erlaubt); Schleifen gelten als unbekannt"""
        g=u.__dict__.setdefault('_nun',{})
        if v in g: return g[v]
        g[v]=False;q=u.k(v);m=u.m;j=lambda w:u.nie_unter_null(w,t+1)
        if q is not None: r=(q[0]==3 and not q[1]>>31) or (q[0]==7 and not (q[1]&B32)>>31) or q[1]&0x7fffffff==0;g[v]=r;return r
        e=m.d(v)
        if e is None or t>40: return False
        c=e.code;T=e.teile;r=False
        if v in u.M: _,_,a,b,mx=u.M[v];r=(mx and any(u.k(x) is not None and u.plus(x) for x in(a,b))) or (j(a) and j(b))
        elif v in u.S: r=j(u.S[v][1])
        elif v in u.G: r=u.G[v][2]
        elif c==BIN:
            a,b,o=T[0][1],T[1][1],T[2][1]
            if e.typ in u.F32: r=(o==2 and (a==b or (j(a) and j(b)))) or (o==0 and j(a) and j(b)) or (o==4 and j(a) and j(b) and u.nie_minus_null(b))
            elif o==10: r=u.bit31_frei(a) or u.bit31_frei(b) or any(u.k(x) is not None and u.k(x)[1]&0x7fffffff==0 for x in(a,b))
            elif o in(11,12): r=u.bit31_frei(a) and u.bit31_frei(b)
        elif c==CAST: r=T[2][1]==5 or (T[2][1] in(7,8,11) and j(T[0][1]))
        elif c==SEL: r=j(T[0][1]) and j(T[1][1])
        elif c==CALL:
            n=re.sub(r'^air\.(fast_)?','',m.ruf(e));A=m.args(e)
            if re.match(r'(fabs|saturate|exp2|sqrt|fract)\.f32$',n) or n.startswith('convert.f.f32.u.'): r=True
            elif n=='fmax.f32': r=any(u.k(x) is not None and u.plus(x) for x in A) or all(j(x) for x in A)
            elif n=='fmin.f32': r=all(j(x) for x in A)
            elif n=='clamp.f32': r=u.plus(A[1])
            elif n=='fma.f32': r=(A[0]==A[1] or (j(A[0]) and j(A[1]))) and j(A[2])
            elif n in('floor.f32','ceil.f32','rint.f32','trunc.f32'): r=j(A[0])
        g[v]=r;return r
    def heisst_gueltig(u,c,d,ja,t=0):
        """Folgt aus "Bedingung c ist wahr" (ja) bzw. "falsch" (nicht ja), dass d nicht unter 0 liegt?"""
        m=u.m;e=m.d(c)
        if e is None or t>8: return False
        T=e.teile;j=lambda x,w:u.heisst_gueltig(x,d,w,t+1)
        if e.code==CMP and T[2][1]<16:
            x,y,q=T[0][1],T[1][1],T[2][1];n=lambda w:u.k(w) is not None and u.k(w)[0]==3 and (u.plus(w) or u.k(w)[1]==0x80000000)
            if x==d and n(y): return q in((1,2,3,9,10,11) if ja else (4,5,6,12,13,14))
            if y==d and n(x): return q in((1,4,5,9,12,13) if ja else (2,3,6,10,11,14))
            return False
        if e.typ!=m.i1: return False
        if e.code==BIN:
            a,b,o=T[0][1],T[1][1],T[2][1]
            if o==10: return ja and (j(a,True) or j(b,True))
            if o==11: return not ja and (j(a,False) or j(b,False))
            if o==12:
                for x,y in((a,b),(b,a)):
                    if u.k(y) is not None and u.k(y)[1]!=0: return j(x,not ja)
            return False
        if e.code==SEL:
            w,f,b=T[0][1],T[1][1],T[2][1]
            if u.k(f) is not None and u.k(f)[1]==0: return ja and (j(b,True) or j(w,True))       # und
            if u.k(w) is not None and u.k(w)[1]!=0: return not ja and (j(b,False) or j(f,False)) # oder
        return False
    def nur_gueltig(u,v,d,g,t=0):
        """Wird v nur dort gebraucht, wo d nicht unter 0 liegt? Dann ist egal, was v bei "keine Loesung" ist."""
        if v in g: return g[v]
        g[v]=False;m=u.m
        if t>60: return False
        for e in u.nutz.get(v,[]):
            c=e.code;T=e.teile
            if c==SEL:
                w,f,b=T[0][1],T[1][1],T[2][1]
                if b==v:
                    if e.typ==m.i1 and u.k(f) is not None and u.k(f)[1]==0 and u.heisst_gueltig(w,d,True): continue
                elif all(x!=v or u.heisst_gueltig(b,d,ja) for x,ja in((w,True),(f,False))): continue
            elif c==BIN and e.typ==m.i1 and T[2][1]==10:
                if any(x!=v and u.heisst_gueltig(x,d,True) for x in e.werte()): continue
            elif not(c in(BIN,UNOP,CMP,INE,EXE,SHU,EXV,INV,FREEZE,CAST) or (c==CALL and re.match(r'air\.(fast_|fma\.)|llvm\.[us](min|max)',m.ruf(e)))): return False
            if e.wert is None or not u.nur_gueltig(e.wert,d,g,t+1): return False
        g[v]=True;return True
    def phasenform(u,d):
        """1 + g*g + g*y mit y = -2*Kosinus und begrenztem Kosinus (Streufunktion): mathematisch >= (1-|g|)^2. Unter 0 kaeme der Wert nur durch Rundung,
        und nur wenn |g| naeher als etwa 0,0006 an 1 liegt. Annahme (nicht nachgewiesen): der Kosinus unterschreitet -1 hoechstens um Rundungsfehler."""
        m=u.m;e=m.d(d)
        if m.ruf(e)!='air.fma.f32': return False
        a,b,c=m.args(e);z=m.d(c);eins=lambda x:u.k(x)==(3,0x3f800000);G=None
        if m.ruf(z)=='air.fma.f32': x,y,w=m.args(z);G=x if x==y and eins(w) else None
        elif z is not None and z.code==BIN and z.teile[2][1]==0 and z.typ in u.F32:
            for x,y in(z.werte(),z.werte()[::-1]):
                q=m.d(x);q=u.P[x][1] if x in u.P else q
                if eins(y) and m.istmul(q) and q.werte()[0]==q.werte()[1]: G=q.werte()[0]
        if G is None or G not in(a,b): return False
        y=b if a==G else a;q=m.d(y)
        if q is not None and q.code==UNOP: y=q.teile[0][1];q=m.d(y)
        if y in u.P: q=u.P[y][1]
        if q is None or q.code!=BIN: return False
        x,w=q.werte();o=q.teile[2][1]
        k=x if o==0 and x==w else (w if u.betrag(x)==0x40000000 else x if u.betrag(w)==0x40000000 else None) if o==2 else None
        if k is None: return False
        r=u.bereich(k);return r[1]<=1.0001 or r[0]>=-1.0001
    def bit31_frei(u,v,t=0):
        """Ist das Vorzeichenbit dieser ganzen Zahl nachweisbar immer 0?"""
        m=u.m;q=u.k(v);j=lambda w:u.bit31_frei(w,t+1)
        if q is not None: return not (q[1]&B32)>>31
        e=m.d(v)
        if e is None or t>20: return False
        c=e.code;T=e.teile
        if c==BIN:
            a,b,o=T[0][1],T[1][1],T[2][1]
            if o==10: return j(a) or j(b)
            if o in(11,12): return j(a) and j(b)
            return o==8 and u.k(b) is not None and 0<u.k(b)[1]&31 and e.typ not in u.F32        # Schieben nach rechts ohne Vorzeichen
        if c==SEL: return j(T[0][1]) and j(T[1][1])
        if c==CAST and T[2][1]==1: z=m.typen[m._t(T[0])];return z[0]==7 and z[1][0]<32       # erweitern aus einem kleineren Typ
        return False
    def rechen_nan(u):
        """u.rechen: Schutzstellen, an denen eine selbst berechnete NaN ankommen kann und wo sie spaeter einen Unterschied macht.
        Das Original verlaesst sich darauf, dass saturate, max und Vergleiche sie zu 0 oder "nein" machen ("keine Loesung" = keine Wirkung).
        Ein Produkt mit so einem Faktor darf deshalb nicht still zu 0 werden (0 bedeutet oft "genau in der Mitte", also volle Wirkung)."""
        m=u.m;u.rechen=set();D={};laden={}
        for e in m.ein:
            if e.code==CALL and re.match(r'air\.(fast_)?(sqrt|rsqrt|log2)\.f32$',m.ruf(e)):
                d=m.args(e)[0]
                if not u.nie_unter_null(d) and not(PHASE and 'log2' in m.ruf(e) and u.phasenform(d)): D.setdefault(d,[]).append(e.wert)
            if e.code==LOAD: laden.setdefault(raum(m,e.teile[0][1]),[]).append(e.wert)
        fak={}
        for v,(e,mul,ueber,summe) in u.P.items():
            for f in mul.werte(): fak.setdefault(f,set()).add(v)
        for d,Q in D.items():
            S=set(Q);L=list(Q);g={}
            def rein(w):
                if w is not None and w not in S: S.add(w);L.append(w)
            while L:
                v=L.pop()
                for e in u.nutz.get(v,[]):
                    c=e.code;T=e.teile
                    if c==SEL:                               # wird v nur bei gueltigem Eingang gewaehlt, kommt hier keine NaN dieser Wurzel durch
                        if any(x==v and not u.heisst_gueltig(T[2][1],d,ja) for x,ja in((T[0][1],True),(T[1][1],False))): rein(e.wert)
                    elif c in(PHI,INE,EXE,SHU,EXV,INV,FREEZE,BIN,UNOP): rein(e.wert)
                    elif c==CAST:
                        if T[2][1] in(0,1,2,7,8,11): rein(e.wert)          # auch gepackte 16-Bit-Zahlen
                    elif c==STORE and v!=T[0][1]:
                        r=raum(m,T[0][1])
                        if r in(0,3):
                            for q in laden.get(r,[]): rein(q)
                    elif c==CALL and e.wert is not None:
                        n=re.sub(r'^air\.(fast_)?','',m.ruf(e));A=m.args(e)
                        if re.match(r'f(max|min)\.f32$',n):
                            if not any(u.k(x) is not None and not nan_bits(u.k(x)) for x in A): rein(e.wert)
                        elif re.match(r'(fma|sqrt|rsqrt|log2|exp2|fabs|fract|floor|ceil|trunc|rint|dfdx|dfdy)\.f32$|dot\.|quad_|simd_(shuffle|broadcast|min|max|sum)',n) or n.startswith('convert.f.'): rein(e.wert)   # auch Bildableitung und Nachbarwerte (quad_shuffle)
            for f in S&fak.keys():
                for v in fak[f]-u.rechen:
                    if not u.nur_gueltig(v,d,g): u.rechen.add(v)
    # ---- 3c. Welche Werte sind nachweisbar immer endlich (nie unendlich, nie NaN)? Zahlenbereich (von, bis, NaN moeglich)
    def bereich(u,v,t=0):
        g=u.__dict__.setdefault('_ber',{});ALLES=(-math.inf,math.inf,True)
        if v in g: return g[v]
        g[v]=ALLES;q=u.k(v);m=u.m
        if q is not None:
            if q[0]==3 and u.betrag(v)<INF: x=F(q[1]) if u.betrag(v)>=MIN else 0.0;g[v]=(x,x,False)
            return g[v]
        e=m.d(v)
        if e is None or t>60: return ALLES
        c=e.code;T=e.teile;I=lambda w:u.bereich(w,t+1);G=3e38;r=ALLES
        def dicht(lo,hi,nan):                                # Ueberlauf wird unendlich; kleiner Aufschlag fuer die Rundung
            lo-=abs(lo)*1e-5;hi+=abs(hi)*1e-5
            if 0<lo<1.2e-38: lo=0.0                          # Unterlauf wird auf der GPU zu 0
            if -1.2e-38<hi<0: hi=0.0
            return (lo if lo>-G else -math.inf,hi if hi<G else math.inf,nan)
        def mal(a,b):
            un=any(math.isinf(x) for x in a[:2]+b[:2]);P=[0.0 if x==0 or y==0 else x*y for x in a[:2] for y in b[:2]]
            return dicht(min(P),max(P),a[2] or b[2] or (un and (a[0]<=0<=a[1] or b[0]<=0<=b[1])))
        def plus(a,b): return dicht(a[0]+b[0],a[1]+b[1],a[2] or b[2] or (a[0]==-math.inf and b[1]==math.inf) or (a[1]==math.inf and b[0]==-math.inf))
        neg=lambda a:(-a[1],-a[0],a[2]);huelle=lambda *L:(min(x[0] for x in L),max(x[1] for x in L),any(x[2] for x in L))
        def maxmin(a,b,mx):                                  # ist eine Seite NaN, gilt die andere
            if a[2] and b[2]: return (-math.inf,math.inf,True)
            f=max if mx else min;L=[(f(a[0],b[0]),f(a[1],b[1]),False)]
            if a[2]: L.append(b)
            if b[2]: L.append(a[:2]+(False,))
            return huelle(*L)[:2]+(False,)
        if v in u.P: _,mul,ueber,summe=u.P[v];r=huelle(I(T[0][1]),I(T[1][1])) if ueber is None else huelle((0.0,0.0,False),I(mul.wert))
        elif v in u.M: _,_,p,q,mx=u.M[v];r=maxmin(I(p),I(q),mx)
        elif v in u.S: r=huelle((0.0,0.0,False),I(u.S[v][1]))
        elif v in u.G: a=I(u.G[v][1]);r=(max(a[0],0.0),max(a[1],0.0),False) if u.G[v][2] else (min(a[0],0.0),min(a[1],0.0),False)
        elif c==BIN and e.typ in u.F32:
            o=T[2][1];a,b=I(T[0][1]),I(T[1][1])
            if o==2: r=mal(a,b);r=(max(r[0],0.0),r[1],r[2]) if T[0][1]==T[1][1] else r
            elif o==0: r=plus(a,b)
            elif o==1: r=plus(a,neg(b))
            elif o==4 and (b[0]>1e-37 or b[1]<-1e-37) and not math.isinf(b[0]+b[1]): r=mal(a,(1/b[1],1/b[0],b[2]))
        elif c==UNOP: r=neg(I(T[0][1]))
        elif c==SEL and e.typ in u.F32: r=huelle(I(T[0][1]),I(T[1][1]))
        elif c==PHI and e.typ in u.F32: r=huelle(*[I(x[1]) for x in T if x[0]=='s'])
        elif c==FREEZE: r=I(T[0][1])
        elif c==CAST:
            o=T[2][1];z=m.typen[m._t(T[0])]
            if o in(5,6) and z[0]==7: n=z[1][0];r=(0.0 if o==5 else -2.0**(n-1),2.0**n,False)
            elif o==11 and e.typ in u.F32 and T[0][1] in u.S: r=I(T[0][1])
            elif o==11 and e.typ in u.F32 and m.bits(T[0][1]) is not None: r=I(m.bits(T[0][1]))
        elif c==CALL:
            n=re.sub(r'^air\.(fast_)?','',m.ruf(e));A=m.args(e)
            if n=='saturate.f32': r=(0.0,1.0,False)
            elif n=='fabs.f32': a=I(A[0]);r=(0.0 if a[0]<=0<=a[1] else min(abs(a[0]),abs(a[1])),max(abs(a[0]),abs(a[1])),a[2])
            elif n in('fmax.f32','fmin.f32'): r=maxmin(I(A[0]),I(A[1]),'max' in n)
            elif n=='fma.f32':
                a,b=I(A[0]),I(A[1]);p=mal(a,b);p=(max(p[0],0.0),p[1],p[2]) if A[0]==A[1] else p;r=plus(p,I(A[2]))
            elif n=='sqrt.f32': a=I(A[0]);r=(0.0,math.sqrt(a[1])*1.001 if a[1]<math.inf else math.inf,a[2] or a[0]<0) if a[1]>=0 else ALLES
            elif n in('sin.f32','cos.f32'): a=I(A[0]);r=(-1.001,1.001,a[2] or math.isinf(a[0]) or math.isinf(a[1]))
            elif n=='fract.f32': a=I(A[0]);r=(0.0,1.0,a[2] or math.isinf(a[0]) or math.isinf(a[1]))
            elif n in('floor.f32','ceil.f32','rint.f32','trunc.f32'): a=I(A[0]);r=(a[0]-1,a[1]+1,a[2])
            elif n=='exp2.f32': a=I(A[0]);r=(0.0,2.0**min(a[1]+.01,200) if a[1]<127 else math.inf,a[2])
            elif n=='rsqrt.f32': a=I(A[0]);r=(-math.inf if a[0]<1e-37 and a[1]>-1e-37 and not u.nie_minus_null(A[0]) else 0.0,1.001/math.sqrt(a[0]) if a[0]>1e-37 else math.inf,a[2] or a[0]<0)
            elif n=='log2.f32': a=I(A[0]);r=(math.log2(a[0])-.01 if a[0]>1e-37 else -math.inf,math.log2(a[1])+.01 if 0<a[1]<math.inf else math.inf,a[2] or a[0]<0)
        if r[0]!=r[0] or r[1]!=r[1]: r=ALLES
        g[v]=r;return r
    def endlich(u,v): r=u.bereich(v);return not r[2] and r[0]>-math.inf and r[1]<math.inf
    # ---- 4. Verbraucher, bei denen NaN dasselbe ergibt wie 0
    def schluckt(u,e,v,n=0):
        m=u.m;c=e.code;T=e.teile
        if n>6: return False
        if c==SEL and e.wert in u.G and v==u.G[e.wert][1]: return True
        if c==CMP and u.nutz.get(e.wert) and all(w.wert in u.G and u.G[w.wert][1]==v for w in u.nutz[e.wert]): return True
        if c==CALL:
            r=m.ruf(e);A=m.args(e)
            if r=='air.fast_saturate.f32': return True
            if r=='air.fast_fmax.f32': return (A[0]==v and u.plus(A[1])) or (A[1]==v and u.plus(A[0]))
            return False
        if c==CAST: return T[2][1] in(3,4) or (T[2][1]==11 and u.alle_schlucken(e.wert,n+1))
        if c==CMP and T[2][1]<16:
            x,y,q=T[0][1],T[1][1],T[2][1]
            if x==y: return False
            if x==v: return (q==2 and u.plus(y)) or (q==3 and u.plus(y,False)) or (q==1 and u.k(y) is not None and u.betrag(y)>=MIN)
            return (q==4 and u.plus(x)) or (q==5 and u.plus(x,False)) or (q==1 and u.k(x) is not None and u.betrag(x)>=MIN)
        if c==SEL and v in(T[0][1],T[1][1]) and v!=T[2][1]:
            if e.wert in u.P or e.wert in u.M or e.wert in u.S: return False
            return u.alle_schlucken(e.wert,n+1)
        return False
    def alter_schutz(u,e,v,n=0):
        """Dient v hier nur der alten Pruefung |v| < winzig einer Schutzstelle, die gleich wegfaellt?"""
        m=u.m
        if n>5: return False
        if m.ruf(e)=='air.fast_fabs.f32' or (m.fminform and m.ruf(e)=='air.fast_fmin.f32') or (e.code==CMP and m.klein(e.wert) is not None) or (m.bin_(e,11) and e.typ==m.i1 and m.klein(e.wert)):
            return all(u.alter_schutz(w,e.wert,n+1) for w in u.nutz.get(e.wert,[]))
        return e.code==SEL and e.wert in u.P and e.wert not in u.bleibt and e.teile[2][1]==v and v not in(e.teile[0][1],e.teile[1][1])
    def alle_schlucken(u,v,n=0):
        """Darf v (eigentlich 0) ungeprueft als NaN weiterlaufen?"""
        m=u.m
        for e in u.nutz.get(v,[]):
            if u.alter_schutz(e,v): continue
            if m.istmul(e) and id(e) in u.vonP:              # Faktor eines weiteren geschuetzten Produkts
                q=u.vonP[id(e)]
                if e.werte().count(v)==1 and q not in u.bleibt and all(w.wert==q for w in u.nutz.get(e.wert,[]) if w.wert not in u.bitsP) and u.P[q][3] is None:
                    if u.art[q]=='frei' and u.P[q][2] is None and u.alle_schlucken(q,n+1): continue       # C*NaN bleibt NaN: dann muessen dessen Verbraucher schlucken
                    if q in u.ohne: continue                                                             # dessen Verbraucher nehmen NaN schon wie 0
                    if u.art[q]=='pruefen': u.muss.add(q);continue                                       # dort wird geprueft: NaN wird 0
                return False
            if not u.schluckt(e,v,n): return n==0 and WELTEN and u.welten(v)
        return True
    def welten(u,v):
        """Zwei gedachte Laeufe: v = 0 und v = NaN. Kommt an jeder Stelle, die den Wert weitergibt oder steuert, in beiden Laeufen dasselbe heraus? Werte: ('z',Bits) feste Zahl, ('b',0/1), ('g',Nummer) unbekannt aber gleich, None verschieden."""
        m=u.m;NAN=0x7fc00000;W={v:(('z',0),('z',NAN))};offen=[u.pos[id(e)] for e in u.nutz.get(v,[]) if not u.alter_schutz(e,v)];da=set();muss=set();zahl=0
        def wert(x):
            if x in W: return W[x]
            q=u.k(x)
            if q is not None:
                a=('z',q[1]&B32) if m.wt[x][1] in u.F32 or m.wt[x][1] in m.i32 else ('b',int(q[1]!=0)) if m.wt[x][1]==m.i1 else ('g',x);return (a,a)
            return (('g',x),('g',x))
        nan=lambda a:a is not None and a[0]=='z' and (a[1]&0x7fffffff)>INF
        def rechne(e,i):
            c=e.code;T=e.teile;A=lambda x:wert(x)[i]
            if c==CMP and T[2][1]<16:
                a,b,p=A(T[0][1]),A(T[1][1]),T[2][1]
                if nan(a) or nan(b): return ('b',int(p&8!=0))
                if a is None or b is None or a[0]!='z' or b[0]!='z': return None
                x,y=F(a[1]) if a[1]&INF else 0.0,F(b[1]) if b[1]&INF else 0.0;return ('b',int(p&(1 if x==y else 2 if x>y else 4)!=0))
            if c==SEL:
                b=A(T[2][1])
                if b is None or b[0]!='b': return A(T[0][1]) if b is not None and A(T[0][1])==A(T[1][1]) else None
                return A(T[0 if b[1] else 1][1])
            if c==BIN and e.typ==m.i1:
                a,b,o=A(T[0][1]),A(T[1][1]),T[2][1]
                for x,y in((a,b),(b,a)):
                    if x is not None and x[0]=='b':
                        if o==10: return y if x[1] else x
                        if o==11: return x if x[1] else y
                        if o==12 and y is not None and y[0]=='b': return ('b',x[1]^y[1])
                return None
            if c==CAST and T[2][1]==11 and (e.typ in u.F32 or e.typ in m.i32) and (m.wt[T[0][1]][1] in u.F32 or m.wt[T[0][1]][1] in m.i32): return A(T[0][1])
            if c==CAST and T[2][1] in(3,4): return ('z',0) if A(T[0][1]) in(('z',0),('z',B32>>1),('z',NAN)) else None
            if c==UNOP: a=A(T[0][1]);return None if a is None or a[0]!='z' else ('z',NAN if nan(a) else a[1]^1<<31)
            if c==CALL:
                n=m.ruf(e);a=m.args(e)
                if n=='air.fast_fabs.f32': x=A(a[0]);return None if x is None or x[0]!='z' else ('z',NAN if nan(x) else x[1]&0x7fffffff)
                if n=='air.fast_saturate.f32': x=A(a[0]);return None if x is None or x[0]!='z' else ('z',0 if nan(x) or x[1]>>31 or not x[1]&INF else min(x[1],0x3f800000))
                if n in('air.fast_fmax.f32','air.fast_fmin.f32'):
                    x,y=A(a[0]),A(a[1])
                    if nan(x): return y
                    if nan(y): return x
                    if x is None or y is None or x[0]!='z' or y[0]!='z': return None
                    p,q=F(x[1]) if x[1]&INF else 0.0,F(y[1]) if y[1]&INF else 0.0
                    if p==q: return x if x==y else None
                    return x if (p>q)==(n=='air.fast_fmax.f32') else y
            return None
        while offen:
            offen.sort();i=offen.pop(0)
            if i in da: continue
            da.add(i);zahl+=1;e=m.ein[i]
            if zahl>48: return False
            if all(wert(x)[0]==wert(x)[1] is not None for x in e.werte()): continue              # beide Laeufe gleich: hier endet der Unterschied
            if m.istmul(e) and id(e) in u.vonP:                                                 # Faktor eines weiteren geschuetzten Produkts: dort wird geprueft
                q=u.vonP[id(e)];x=[w for w in e.werte() if wert(w)[0]!=wert(w)[1] or wert(w)[0] is None]
                if len(x)==1 and e.werte().count(x[0])==1 and wert(x[0])==(('z',0),('z',NAN)) and q not in u.bleibt and all(w.wert==q for w in u.nutz.get(e.wert,[]) if w.wert not in u.bitsP) and u.P[q][3] is None and (q in u.ohne or u.art[q]=='pruefen'):
                    if q not in u.ohne: muss.add(q)
                    continue
                return False
            if e.wert is None or e.code not in(CMP,SEL,BIN,CAST,UNOP,CALL): return False
            if e.wert in u.P and u.alter_schutz(e,v): continue
            r=(rechne(e,0),rechne(e,1))
            if r[0] is None and r[1] is None: return False
            W[e.wert]=r
            if r[0]==r[1]: continue
            offen+=[u.pos[id(w)] for w in u.nutz.get(e.wert,[])]
        u.muss|=muss;u.Z['welten']+=1;return True
    def lockt(u,v,n=0):
        """Liest eine Rechnung mit Freigabe (reassoc oder contract) den Wert v unmittelbar? Dann darf dort kein nacktes Produkt stehen: Der Uebersetzer
        verschmilzt oder ordnet um, schon wenn nur der Leser die Freigabe traegt (gemessen auf dem M5)."""
        for e in u.nutz.get(v,[]):
            if u.freigabe(e): return True
            if (e.code==UNOP or (e.code==CAST and e.teile[2][1]==11) or (e.wert in u.S and u.S[e.wert][1]==v)) and n<5 and u.lockt(e.wert,n+1): return True   # auch durch das Muster S hindurch, das selbst wegfallen kann
        return False
    def freigabe(u,e): return e is not None and e.code==BIN and e.typ in u.F32 and len(e.teile)>3 and e.teile[3][1]&160!=0
    def nie_minus_null(u,v,t=0):
        """nachweisbar nie -0 (und nie winzig negativ); NaN erlaubt"""
        g=u.__dict__.setdefault('_nmn',{});m=u.m
        if v in g: return g[v]
        g[v]=False;k=u.k(v);N=u.nie_unter_null;j=lambda w:u.nie_minus_null(w,t+1)
        if k is not None: g[v]=k[0]==3 and not(k[1]>>31&1 and k[1]&0x7fffffff<MIN);return g[v]
        e=m.d(v)
        if e is None or t>40: return False
        b=u.bereich(v)
        if b[0]>1.2e-38 or b[1]<-1.2e-38: g[v]=True;return True
        c=e.code;T=e.teile;r=False
        plus=lambda x,y:x==y or (N(x) and N(y) and j(x) and j(y))                 # Produkt nie unter +0
        if v in u.P: _,mul,ueber,summe=u.P[v];r=summe is None and (mul.werte()[0]==mul.werte()[1] or all(N(x) for x in mul.werte()))
        elif v in u.M: r=j(u.M[v][2]) and j(u.M[v][3])
        elif v in u.S: r=j(u.S[v][1])
        elif c==BIN and e.typ in u.F32:
            x,y,o=T[0][1],T[1][1],T[2][1]
            r=plus(x,y) if o==2 else N(x) and N(y) and (j(x) or j(y)) if o==0 else False
        elif c==SEL: r=j(T[0][1]) and j(T[1][1])
        elif c==PHI: r=all(j(x[1]) for x in T if x[0]=='s')
        elif c==CAST: r=T[2][1] in(5,6) or (T[2][1]==11 and m.bits(v) is not None and (m.bits(v) in u.P or m.bits(m.bits(v)) is not None) and j(m.bits(v) if m.bits(v) in u.P else m.bits(m.bits(v))))
        elif c==CALL:
            n=re.sub(r'^air\.(fast_)?','',m.ruf(e));A=m.args(e)
            if n in('fabs.f32','saturate.f32','exp2.f32','fract.f32') or n.startswith('convert.f.f32.u.') or n.startswith('convert.f.f32.s.'): r=True
            elif n=='fmax.f32': r=any(u.plus(x) and u.k(x)==(3,0) or u.normal(x) and u.plus(x) for x in A) or all(j(x) for x in A)
            elif n=='fmin.f32': r=all(j(x) for x in A)
            elif n=='fma.f32': r=N(A[2]) and plus(A[0],A[1])
            elif n=='sqrt.f32': r=j(A[0])
        g[v]=r;return r
    def nie_winzig(u,v,t=0):
        """nachweisbar nie eine winzige Zahl (Betrag zwischen 0 und der kleinsten normalen): Ergebnis einer Kommarechnung, die GPU macht dort 0 daraus; NaN erlaubt"""
        g=u.__dict__.setdefault('_nw',{});m=u.m
        if v in g: return g[v]
        k=u.k(v)
        if k is not None: g[v]=k[0]==3 and (k[1]&0x7fffffff==0 or k[1]&0x7fffffff>=MIN);return g[v]
        e=m.d(v);g[v]=False
        if e is None or t>40: return False
        c=e.code;T=e.teile;j=lambda w:u.nie_winzig(w,t+1);r=False
        if v in u.P or v in u.S or v in u.G: r=True if v not in u.P or u.P[v][2] is None else False
        elif v in u.M: r=j(u.M[v][2]) and j(u.M[v][3])
        elif c==BIN: r=e.typ in u.F32
        elif c==UNOP: r=j(T[0][1])
        elif c==SEL: r=e.typ in u.F32 and j(T[0][1]) and j(T[1][1])
        elif c==PHI: g[v]=True;r=e.typ in u.F32 and all(j(x[1]) for x in T if x[0]=='s')          # Schleifen: Annahme wahr, solange kein Eingang widerspricht
        elif c==CAST:
            if T[2][1]==11 and e.typ in u.F32: q=T[0][1];b=m.bits(q);r=(b is not None and m.wt[b][1] in u.F32 and j(b)) or q in u.S
            else: r=T[2][1] in(5,6)
        elif c==CALL:
            n=re.sub(r'^air\.(fast_)?','',m.ruf(e));A=m.args(e)
            if n in('fma.f32','sqrt.f32','rsqrt.f32','exp2.f32','log2.f32','floor.f32','ceil.f32','rint.f32','trunc.f32') or re.match(r'convert\.f\.f32\.[su]\.',n): r=True
            elif n in('fmax.f32','fmin.f32'): r=j(A[0]) and j(A[1])
            elif n in('fabs.f32','saturate.f32'): r=j(A[0])
        g[v]=r;return r
    def kehrwurzel(u,x):
        """Kann x von rsqrt(-0) oder 1/(-0) = -unendlich kommen, waehrend der Uebersetzer x fuer nie negativ haelt? Dann rechnet die alte Pruefung |x| < winzig auf der GPU anders als auf dem Papier und bleibt stehen."""
        m=u.m
        if '_kw' not in u.__dict__:
            S=u._kw=set();L=[e.wert for e in m.ein if m.ruf(e) in('air.fast_rsqrt.f32','air.rsqrt.f32') and not u.nie_minus_null(m.args(e)[0])]
            L+=[e.wert for e in m.ein if e.code==BIN and e.teile[2][1]==4 and e.typ in u.F32 and u.nie_unter_null(e.teile[1][1]) and not u.nie_minus_null(e.teile[1][1])];S|=set(L)   # 1/x mit x >= 0: bei x = -0 dasselbe
            while L:
                v=L.pop()
                for e in u.nutz.get(v,[]):
                    w=e.wert
                    if w is None or w in S or w in u.P: continue           # hinter einer Schutzstelle ist der Wert schon 0
                    if (e.code==SEL and v in(e.teile[0][1],e.teile[1][1])) or e.code in(BIN,UNOP,PHI,FREEZE) or (e.code==CAST and e.teile[2][1]==11) or re.match(r'air\.(fast_)?(fma|fmin|fmax|fabs|sqrt|floor|ceil|trunc|rint)\.f32$',m.ruf(e)): S.add(w);L.append(w)
        return x in u._kw
    # ---- 5. Umbauen
    def los(u,verschmelzen=False,farbe=False):
        m=u.m;Z=u.Z;E={};nach={};fest={};f0,f=u.f0,u.f
        def neu(nachher,code,teile,typ):
            n=len(m.wt);m.wt.append(('ein',typ));e=Ein(code,teile,n,None,typ);m.defs[n]=e;nach.setdefault(id(nachher),[]).append(e);return n
        genau=set().union(*heikel(m)) if verschmelzen else set()
        vorlage=next((e for e in m.ein if m.ruf(e)=='air.fma.f32'),None)
        if vorlage is not None:
            i=next(i for i,t in enumerate(vorlage.teile) if t[0]=='t');kopf=[vorlage.teile[0],('x',vorlage.teile[1][1]&~(1<<17)),vorlage.teile[i-1],vorlage.teile[i]]
        def produkt(e,mul):
            """a*b, und zwar mit +0 statt -0, wenn das Vorzeichen spaeter zaehlt"""
            a,b=mul.werte()
            if not u.sicht.get(e.wert,0)&V or a==b: return mul.wert
            Z['plus_null']+=1
            return neu(e,CALL,kopf+[('v',a),('v',b),('v',f0)],f)      # ohne Rechenfreiheiten, sonst duerfte der Uebersetzer +0 streichen
        gross=next((v for v,q in m.konst.items() if q[0]==7 and m.wt[v][1] in m.i32 and 0x10000000<=q[1]&B32<B32),None) if farbe else None
        def ersatz(e,mul,sonst):
            """Nur zum Nachsehen ("farbe"): Wo das Original NaN weitergibt und die neue Fassung nicht, steht statt 0 eine riesige Zahl. Wird im Bild etwas grell, zaehlt die Stelle."""
            if gross is None: return sonst
            a,b=mul.werte();o=neu(e,CMP,[('t',a),('v',b),('x',8)],m.i1);g=neu(e,CAST,[('t',gross),('x',f),('x',5)],f);s=neu(e,SEL,[('t',g),('v',sonst),('t',o)],f);Z['farbe']+=1
            return neu(e,SEL,[('t',sonst),('v',s),('t',e.teile[2][1])],f)
        u.art={};u.bleibt=set();u.vonP={};u.bitsP=set();u.muss=set();u.locker=set()
        for v,(e,mul,ueber,summe) in u.P.items():
            a,b=mul.werte();u.vonP[id(mul)]=v
            if ueber is not None: u.bitsP.add(ueber.wert)
            if any(u.betrag(x) is not None and u.betrag(x)<MIN for x in(a,b)): u.art[v]='null'
            elif a==b or u.normal(a) or u.normal(b): u.art[v]='frei'
            elif f0 is None: u.art[v]='alt'
            else:
                ea,eb=u.endlich(a),u.endlich(b)              # 0 mal endlich ist immer 0: geprueft werden muss nur ein Faktor, dessen Gegenueber unendlich oder NaN sein kann
                if ea and eb: u.art[v]='frei'
                elif (ea or eb) and u.einzel(e,a if ea else b) is not None: u.art[v]='einzeln'
                else: u.art[v]='marke' if a in u.marke or b in u.marke else 'rechen' if v in u.rechen else 'pruefen'
            if vorlage is None and u.art[v] in('frei','einzeln','pruefen') and a!=b and u.sicht.get(v,0)&V: u.art[v]='alt'
            if KEHR and (u.kehrwurzel(a) or u.kehrwurzel(b)) and u.art[v]!='null': u.art[v]='alt';Z['kehrwurzel_minus_null']+=1
            if u.freigabe(mul) or u.lockt(v):                # mit Pruefung dazwischen ist es unschaedlich, nackt nicht
                u.locker.add(v);Z['freigabe_im_original']+=1
                if u.art[v]=='frei': u.art[v]='alt'
            if u.art[v] in('marke','alt','rechen'): u.bleibt.add(v)
        ohne=u.ohne=set()
        for v in reversed([v for v in u.P if u.art[v] in('rechen','einzeln') and u.P[v][3] is None and v not in u.locker]):   # schlucken alle Verbraucher NaN wie 0, ist auch hier keine Pruefung noetig
            vorher=set(u.muss)
            if u.alle_schlucken(v): Z[u.art[v]+'_geschluckt']+=1;u.bleibt.discard(v);u.art[v]='pruefen';ohne.add(v)
            else: u.muss=vorher
        Z['alter_schutz_bleibt']+=sum(u.art[v] in('marke','alt') for v in u.bleibt);Z['rechen_bleibt']+=sum(u.art[v]=='rechen' for v in u.bleibt)
        for v,(e,mul,ueber,summe) in reversed(list(u.P.items())):            # von hinten nach vorn; erst entscheiden, wer ohne Pruefung auskommt; wer als Fanggitter dient, behaelt sie
            if u.art[v]=='pruefen' and summe is None and v not in u.muss and v not in ohne and v not in u.locker:
                vorher=set(u.muss)
                if u.alle_schlucken(v): ohne.add(v)
                else: u.muss=vorher
        ohne-=u.muss;belegt=set()
        for v,(e,mul,ueber,summe) in u.P.items():
            art=u.art[v]
            if v in u.bleibt: continue
            if art=='null': E[v]=e.teile[0][1];Z['immer_null']+=1;continue
            if summe is not None:
                if art=='frei': E[v]=summe.wert;Z['schutz_weg']+=1;continue
                if art=='einzeln': a,b=mul.werte();E[v]=neu(e,SEL,[('t',e.teile[0][1]),('v',summe.wert),('t',u.einzel(e,a if u.endlich(a) else b))],e.typ);Z['schutz_einzeln']+=1;continue
                r=summe.wert;o=neu(e,CMP,[('t',r),('v',r),('x',8)],m.i1);E[v]=neu(e,SEL,[('t',ersatz(e,mul,e.teile[0][1])),('v',r),('t',o)],e.typ);Z['schutz_ergebnis']+=1;continue
            N=[w for w in u.nutz.get(v,[]) if not u.alter_schutz(w,v)]
            if verschmelzen and art=='pruefen' and v not in ohne and ueber is None and len(N)==1:                       # erst nach der Addition pruefen: dann wird ein Befehl daraus
                q=N[0]
                if q.code==BIN and q.teile[2][1] in(0,1) and q.typ in u.F32 and q.wert not in genau and mul.wert not in genau and q.werte().count(v)==1 and id(q) not in belegt and not u.sicht.get(q.wert,0) and not(q.teile[2][1]==1 and q.teile[0][1]==v):
                    a,b=q.werte();gegen=b if a==v else a;belegt.add(id(q));q.teile=[(t[0],mul.wert)+tuple(t[2:]) if t[0]!='x' and t[1]==v else t for t in q.teile];q.neu=True
                    r=q.wert;o=neu(q,CMP,[('t',r),('v',r),('x',8)],m.i1);s=neu(q,SEL,[('t',gegen),('v',r),('t',o)],q.typ);E[r]=s;fest[o]=r;fest[s]=r;Z['schutz_summe']+=1;continue
            r=produkt(e,mul)
            if art=='einzeln': a,b=mul.werte();r=neu(e,SEL,[('t',f0),('v',r),('t',u.einzel(e,a if u.endlich(a) else b))],f);Z['schutz_einzeln']+=1
            elif art=='pruefen' and v not in ohne:
                o=neu(e,CMP,[('t',r),('v',r),('x',8)],m.i1);r=neu(e,SEL,[('t',ersatz(e,mul,f0)),('v',r),('t',o)],f);Z['schutz_ergebnis']+=1
            else: Z['schutz_weg' if art=='frei' else 'schutz_unnoetig']+=1
            if ueber is not None and r==mul.wert: r=ueber.wert
            elif ueber is not None: r=neu(e,CAST,[('t',r),('x',ueber.typ),('x',11)],ueber.typ)
            E[v]=r
        for v,(e,y,a,b,mx) in u.M.items():
            fertig=any(u.normal(g) or (mx and u.k(g)==(3,0)) for g in(a,b))                                            # mit fester Zahl gegenueber gibt es den Sonderfall nicht
            if fertig or not u.sicht.get(v,0): E[v]=y.wert;Z['minmax']+=1
            elif u.nie_minus_null(a) and u.nie_minus_null(b) and (not u.sicht.get(v,0)&W or (u.nie_winzig(a) and u.nie_winzig(b))): E[v]=y.wert;Z['minmax_nie_minus_null']+=1
            else:                                            # beide gleich (dazu gehoert: beide 0) -> verknuepfte Bits; ein Befehl weniger, fuer jede Eingabe dasselbe
                o=neu(e,CMP,[('t',a),('v',b),('x',1)],m.i1);E[v]=neu(e,SEL,[('t',e.teile[0][1]),('v',y.wert),('t',o)],e.typ);Z['minmax_bleibt']+=1
        for v,(e,x,mx) in u.G.items():                       # ein Befehl mit der festen Zahl 0 statt Vergleich mit einer Zahl aus dem Speicher
            c=m.d(e.teile[2][1])
            if c.teile[2][1] in(3,5): g=e.teile[1];o=neu(e,CMP,[('t',x),('v',g[1]),('x',2 if mx else 4)],m.i1);E[v]=neu(e,SEL,[('t',x),('v',g[1]),('t',o)],e.typ);Z['boden_null']+=1
        for v,(e,x) in u.N.items():
            if not u.sicht.get(v,0)&V: E[v]=x;Z['nullzeichen_weg']+=1
            else: Z['nullzeichen_bleibt']+=1
        for v,(e,x,q) in u.S.items():
            if u.nie_winzig(x) and not(m.d(x) is not None and m.d(x).code==BIN and u.lockt(v)) and not u.kehrwurzel(x): E[v]=x;Z['winzig_nie']+=1
            elif not u.sicht.get(v,0)&W and not(KEHR and u.kehrwurzel(x)) and not(m.d(x) is not None and m.d(x).code==BIN and u.lockt(v)): E[v]=x;Z['winzig']+=1
            else: Z['winzig_bleibt']+=1
        if verschmelzen:
            for e in m.ein:
                if e.code!=BIN or e.typ not in u.F32: continue
                o=e.teile[2][1];g=32 if o in(0,1,2) else 80 if o==4 and u.k(e.teile[0][1])==(3,0x3f800000) else 0
                if not g: continue
                if e.wert in genau: Z['genau']+=1;continue
                alt=e.teile[3][1] if len(e.teile)>3 else 0;e.teile=e.teile[:3]+[('x',alt|g)];e.neu=True;Z['frei_gerechnet']+=1
        def ziel(v,ausser=None):
            n=0
            while v in E and v!=ausser and n<200: v=E[v];n+=1
            return v
        def nie(c,n=0):
            q=m.d(c)
            if q is None or n>4: return False
            if q.code==CMP and q.teile[2][1]==8: return not u.bereich(q.teile[0][1])[2] and not u.bereich(q.teile[1][1])[2]
            if q.typ==m.i1 and q.code==BIN: a,b=q.werte();return nie(a,n+1) and nie(b,n+1) if q.teile[2][1]==11 else (nie(a,n+1) or nie(b,n+1)) if q.teile[2][1]==10 else False
            return False
        for e in m.ein:
            if e.code==SEL and e.wert not in E and e.wert not in u.P and e.wert not in u.M and e.wert not in u.S and nie(e.teile[2][1]): E[e.wert]=e.teile[1][1];Z['nan_nie']+=1
        L=[]
        for e in m.ein: L.append(e);L+=nach.get(id(e),[])
        for e in L:
            roh=fest.get(e.wert);T=[(t[0],ziel(t[1],roh))+tuple(t[2:]) if t[0] in('t','v','s') else t for t in e.teile]
            if T!=e.teile: e.teile=T;e.neu=True
        rein={BIN,CAST,SEL,EXE,INE,SHU,CMP,EXV,INV,UNOP,GEP,PHI,FREEZE};lebt=set();st=[]
        for e in L:
            if not(e.code in rein or (e.code==CALL and re.match(r'air\.(fast_|fma\.)',m.ruf(e)))): lebt.add(id(e));st+=e.werte()
        while st:
            v=st.pop();e=m.defs.get(v)
            if e is not None and id(e) not in lebt: lebt.add(id(e));st+=e.werte()
        Z['vorher']=len(m.ein);m.ein=[e for e in L if id(e) in lebt];Z['nachher']=len(m.ein);return Z
def wandle(pfad,regeln):
    """regeln: 'exakt', dazu wahlweise 'verschmelzen' (wirkt nur in Shadern, die keine Puffer schreiben), 'bild' (Pufferschreiber ganz unveraendert lassen),
    'farbe' (nur zum Nachsehen: grelle Zahl, wo das Original eine NaN weitergegeben haette)"""
    K,L=ib.lies(pfad);bc=ib.bitcode(L);m=Modul(bc);m.fminform='fminform' in regeln;p=schreibt_puffer(m)
    if p and 'bild' in regeln: return open(pfad,'rb').read(),dict(puffer=1)
    Z=Umbau(m).los('verschmelzen' in regeln and not p,'farbe' in regeln);Z['puffer']=int(p);return ib.setze(K,L,schreibe(m,bc)),Z
