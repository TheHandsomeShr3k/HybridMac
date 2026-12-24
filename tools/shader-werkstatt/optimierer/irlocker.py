# SPDX-License-Identifier: GPL-3.0-or-later
"""irlocker.py: "lockerer rechnen auf unsere Art" direkt an der uebersetzten Shaderdatei (.ir), nur in eigenen Kopien.

Regeln (Name -> Wirkung):
  schutz  "0 mal alles = 0" bleibt, wird aber am ERGEBNIS geprueft statt an beiden Faktoren (0 mal unendlich gibt weiter 0, nie NaN).
          Folgt eine Addition, wird erst danach geprueft; bei NaN gilt der andere Summand. Konstante Faktoren und Quadrate brauchen keine Pruefung.
  minmax  max/min ohne die Sonderbehandlung von -0/+0 und winzigen Zahlen (kein NaN-Risiko)
  fma     Multiplizieren und Addieren duerfen verschmelzen (contract, nsz); Division als Kehrwert mal Zaehler (arcp, afn)
  fmas    sichere Fassung von fma, nur in reinen Bildshadern: Genau bleiben alle Stellen, die ohne nachweisbare Untergrenze in eine Wurzel oder
          einen Logarithmus laufen, die auf ganze Zahlen gerundet werden (Adressen) und die Form a*b +- c*d. Genaehert wird nur 1/x, sonst keine Division
  null    zu schutz: Wo ein Produkt sein Vorzeichen weitergibt (1/x, Vorzeichenbit, Wurzel im Nenner), wird +0 addiert. Aus -0 wird dann wieder +0 wie bisher
  kehrwert nur 1/x darf genaehert gerechnet werden (arcp, afn), wie auf der Konsole (v_rcp_f32); jede andere Division bleibt exakt
  offen   (nur zum Vergleich, wie der Upstream) Schutz ganz weglassen: 0 mal unendlich wird NaN
  bild    (Einschraenkung) nur Shader umbauen, die ausschliesslich Texturen oder Farben schreiben. Wer Puffer schreibt, bleibt unveraendert
  bildk   (Einschraenkung) wie bild, aber Pufferschreiber bekommen die Regel kehrwert (sie aendert nichts an NaN, nur die letzte Stelle von 1/x)
  faenger jede geschriebene Zahl wird vor dem Schreiben geprueft, NaN wird 0
"""
import struct,sys,re
from pathlib import Path
import bitstrom as bs, irbau as ib
MIN=0x00800000
BIN,CAST,GEP,SEL,EXE,INE,SHU,CMP,RET,BR,SWI,PHI,LOAD,STORE,CALL,EXV,INV,UNOP=2,3,43,29,6,7,8,28,10,11,12,16,20,44,34,26,27,56
class Ein:   # eine Anweisung: teile = Liste aus ('x',Zahl) | ('v',Wert) | ('t',Wert mit moeglichem Typ) | ('s',Wert, Phi)
    __slots__=('code','teile','wert','satz','typ','neu')
    def __init__(s,code,teile,wert=None,satz=None,typ=None): s.code=code;s.teile=teile;s.wert=wert;s.satz=satz;s.typ=typ;s.neu=satz is None
    def werte(s): return [t[1] for t in s.teile if t[0]!='x']
class Modul:
    ZAEHLT_NICHT=(33,35,55,60)      # Zeilenangaben, Buendel und Blockadressen zaehlen nicht als Anweisung
    def __init__(m,bc):
        o,n=struct.unpack('<II',bc[8:16]);m.W=bs.lies(bc[o:o+n]);m.mod=next(b for b in m.W if b.nr==8);str_=next(b for b in m.W if b.nr==23)
        m.str=next(t.blob for t in str_.teile if isinstance(t,bs.Satz));m.typen=[];m.namen={};m.wt=[];m.konst={}
        T=next(b for b in m.mod.teile if isinstance(b,bs.Block) and b.nr==17)
        for t in T.teile:
            if isinstance(t,bs.Satz) and t.code not in(1,19): m.typen.append((t.code,t.ops))
        m.f32=[i for i,t in enumerate(m.typen) if t[0]==3];m.i32=[i for i,t in enumerate(m.typen) if t[0]==7 and t[1]==[32]];m.i1=next((i for i,t in enumerate(m.typen) if t[0]==7 and t[1]==[1]),None)
        fs=[]
        for t in m.mod.teile:
            if isinstance(t,bs.Satz):
                if t.code==7: m.wt.append(('global',t.ops[2]))
                elif t.code==8: m.namen[len(m.wt)]=m.str[t.ops[0]:t.ops[0]+t.ops[1]].decode();fs.append((len(m.wt),t.ops));m.wt.append(('fn',t.ops[2]))
                elif t.code in(9,14): m.wt.append(('alias',0))
            elif isinstance(t,bs.Block) and t.nr==11: m._konst(t)
        kerne=[b for b in m.mod.teile if isinstance(b,bs.Block) and b.nr==12];m.einfach=len(kerne)==1
        m.F=kerne[0];m.rumpf=[i for i,o in fs if o[4]==0];m.kerne=kerne;m.fty=next(o for i,o in fs if o[4]==0)   # erster Funktionskopf mit Rumpf (isproto=0)
        ty=m.typen[m.fty[2]];assert ty[0]==21,ty
        for p in ty[1][2:]: m.wt.append(('arg',p))
        m.ein=[];m.rahmen=[];m.hinten=[]
        for t in m.F.teile:
            if isinstance(t,bs.Block):
                if t.nr==11: m._konst(t)
                elif t.nr in(14,18): continue               # Namen einzelner Werte und Verwendungslisten: werden nicht gebraucht
                (m.hinten if m.ein else m.rahmen).append(t);continue   # Anhaenge (Block 16) stehen hinter den Anweisungen und muessen dort bleiben
            if isinstance(t,tuple): m.rahmen.append(t);continue
            if t.code==1: m.rahmen.append(t);continue        # Zahl der Grundbloecke
            m.ein.append(t)
        m.basis=len(m.wt);m.defs={};L=[]
        for t in m.ein:
            e=m._lies(t,len(m.wt));L.append(e)
            if e.typ is not None: e.wert=len(m.wt);m.wt.append(('ein',e.typ));m.defs[e.wert]=e
        m.ein=L;m.alteid={id(e):i for i,e in enumerate(e for e in L if e.code not in m.ZAEHLT_NICHT)}
    def _konst(m,B):
        ty=None
        for t in B.teile:
            if not isinstance(t,bs.Satz): continue
            if t.code==1: ty=t.ops[0];continue
            n=len(m.wt);m.wt.append(('konst',ty));k=m.typen[ty]
            if t.code==2: m.konst[n]=(k[0],0)
            elif t.code==6 and k[0]==3: m.konst[n]=(3,t.ops[0])
            elif t.code==4: v=t.ops[0];m.konst[n]=(7,-(v>>1) if v&1 and v!=1 else (-(1<<31) if v==1 else v>>1))
    def tid(m,v): return m.wt[v][1]
    def ist_f32(m,v): return m.wt[v][0] in('ein','konst','arg') and m.tid(v) in m.f32
    def _lies(m,t,n):
        o=t.ops;c=t.code;T=[];i=0
        def typwert():
            nonlocal i
            r=o[i];i+=1
            if r>n or r>=1<<31:          # Vorwaertsbezug: Typ steht dahinter
                r=r-(1<<32) if r>=1<<31 else r;y=o[i];i+=1;T.append(('t',n-r,y));return
            T.append(('t',n-r))
        def wert():
            nonlocal i
            r=o[i];i+=1;r=r-(1<<32) if r>=1<<31 else r;T.append(('v',n-r))
        def rest():
            nonlocal i
            while i<len(o): T.append(('x',o[i]));i+=1
        typ=None
        if c==BIN: typwert();wert();rest();typ=m._t(T[0])
        elif c==UNOP: typwert();rest();typ=m._t(T[0])
        elif c==CAST: typwert();typ=o[i];rest()
        elif c==EXE: typwert();typwert();y=m.typen[m._t(T[0])];typ=y[1][1]
        elif c==INE: typwert();wert();typwert();typ=m._t(T[0])
        elif c==SHU: typwert();wert();typwert();k=m.typen[m._t(T[2])][1][0];q=m.typen[m._t(T[0])][1][1];typ=next((j for j,x in enumerate(m.typen) if x[0]==10 and x[1][:2]==[k,q]),m._t(T[0]))
        elif c==CMP: typwert();wert();rest();typ=m.i1 if m.typen[m._t(T[0])][0]!=10 else -1
        elif c==SEL: typwert();wert();typwert();rest();typ=m._t(T[0])
        elif c==PHI:
            typ=o[0];T.append(('x',o[0]));i=1
            while i+1<len(o): r=o[i];r=-(r>>1) if r&1 else r>>1;T.append(('s',n-r));T.append(('x',o[i+1]));i+=2
            rest()
        elif c==RET:
            if o: typwert()
        elif c==BR:
            T=[('x',x) for x in o[:2]];i=2
            if len(o)>2: wert()
        elif c==SWI: T=[('x',o[0])];i=1;wert();T+=[('x',x) for x in o[2:]];i=len(o)
        elif c==LOAD: typwert();typ=o[i];rest()
        elif c==STORE: typwert();typwert();rest()
        elif c==GEP:
            T=[('x',o[0]),('x',o[1])];i=2
            while i<len(o): typwert()
            typ=-2
        elif c==CALL:
            T=[('x',o[0]),('x',o[1])];i=2
            if o[1]>>17&1: T.append(('x',o[2]));i=3
            assert o[1]>>15&1;fy=o[i];T.append(('x',fy));i+=1;typwert();y=m.typen[fy];assert y[0]==21 and not y[1][0]
            for _ in y[1][2:]: wert()
            typ=y[1][1] if m.typen[y[1][1]][0]!=2 else None;assert i==len(o),(o,T)
        elif c==EXV: typwert();y=m.typen[m._t(T[0])];typ=y[1][1+o[i]] if y[0] in(18,20) else -1;rest()
        elif c==INV: typwert();typwert();rest();typ=m._t(T[0])
        elif c in(15,33,35): rest()
        elif c==58: typwert();typ=m._t(T[0])
        elif c==19: typ=-2;T=[('x',o[0]),('x',o[1]),('a',o[2])]+[('x',x) for x in o[3:]]
        elif c==59: typwert();typwert();rest();typ=m._t(T[1])                      # atomicrmw
        elif c==46:                                                              # cmpxchg liefert {Wert, i1}
            typwert();typwert();wert();rest();q=m._t(T[1]);typ=next((j for j,x in enumerate(m.typen) if x[0]==18 and x[1][1:]==[q,m.i1]),-1)
        elif c in(36,): rest()
        else: raise NotImplementedError('Anweisung %d %s'%(c,o[:8]))
        return Ein(c,T,None,t,typ)
    def _t(m,x): return x[2] if len(x)>2 else m.wt[x[1]][1]
    # ---- Fragen an den Code
    def ruf(m,e): return m.namen.get(next(t for t in e.teile if t[0]=='t')[1],'?') if e and e.code==CALL else ''
    def args(m,e): i=next(i for i,t in enumerate(e.teile) if t[0]=='t');return [t[1] for t in e.teile[i+1:]]
    def d(m,v): return m.defs.get(v)
    def null(m,v): return m.konst.get(v,(0,1))[1]==0 and v in m.konst
    def istmul(m,e): return e is not None and e.code==BIN and e.teile[2][1]==2 and e.typ in m.f32
    def bin_(m,e,o): return e is not None and e.code==BIN and e.teile[2][1]==o
    def klein(m,c):
        """Bedingung "|x| < kleinste normale Zahl" (auch mehrere mit ODER): Liste der geprueften Werte, sonst None"""
        e=m.d(c)
        if e is None: return None
        if e.code==CMP and e.teile[2][1]==4 and m.konst.get(e.teile[1][1])==(3,MIN):
            f=m.d(e.teile[0][1]);return [m.args(f)[0]] if m.ruf(f)=='air.fast_fabs.f32' else [('ohne',e.teile[0][1])]
        if m.bin_(e,11) and e.typ==m.i1:
            a,b=m.klein(e.teile[0][1]),m.klein(e.teile[1][1]);return a+b if a and b else None
    def bits(m,v):
        """Wert hinter bitcast"""
        e=m.d(v);return e.teile[0][1] if e is not None and e.code==CAST and e.teile[2][1]==11 else None
WURZEL=re.compile(r'air\.(fast_)?(sqrt|rsqrt|log2|log10|log|pow|powr|acos|asin)\.')
RUNDEN=re.compile(r'air\.(fast_)?(floor|ceil|fract|rint|round|trunc)\.')
def heikel(m):
    """Regel "fmas": Werte, die genau gerechnet bleiben muessen, als drei Mengen. Fuehrt der Weg ueber den Speicher des Shaders, zaehlt alles, was dort hineinlaeuft.
    wurzel: laeuft ohne nachweisbare Untergrenze 0 in eine Wurzel oder einen Logarithmus (knapp unter 0 gaebe NaN)
    ganz:   wird spaeter auf eine ganze Zahl gerundet (Adressen, Kachelnummern)
    paar:   a*b +- c*d (muss bei gleichen Produkten genau 0 bleiben)"""
    F32=set(m.f32);merk={}
    k=lambda v:m.konst.get(v)
    def positiv(v,t=0):
        """nachweisbar nie unter 0"""
        if v in merk: return merk[v]
        if t>16: return False
        merk[v]=False;q=k(v);r=False
        if q is not None: r=q[0]==3 and not q[1]>>31 or q[1]==0 or (q[0]==7 and not (q[1]&0xffffffff)>>31)
        else:
            e=m.d(v)
            if e is not None:
                if e.code==BIN and e.typ in F32:
                    a,b,o=e.teile[0][1],e.teile[1][1],e.teile[2][1]
                    r=(o==2 and (a==b or positiv(a,t+1) and positiv(b,t+1))) or (o in(0,4) and positiv(a,t+1) and positiv(b,t+1))
                elif e.code==BIN and e.teile[2][1]==10: r=any(k(x) is not None and not (k(x)[1]&0xffffffff)>>31 for x in e.werte())
                elif e.code==CAST and e.teile[2][1]==11: r=positiv(e.teile[0][1],t+1)
                elif e.code==CAST and e.teile[2][1]==5: r=True
                elif e.code==SEL: r=positiv(e.teile[0][1],t+1) and positiv(e.teile[1][1],t+1)
                elif e.code==CALL:
                    c=m.ruf(e);A=m.args(e)
                    if re.search(r'fabs|saturate|sqrt|exp2',c): r=True
                    elif 'fmax' in c: r=any(positiv(x,t+1) for x in A)
                    elif 'fmin' in c: r=all(positiv(x,t+1) for x in A)
                    elif c=='air.fma.f32': r=(A[0]==A[1] or positiv(A[0],t+1) and positiv(A[1],t+1)) and positiv(A[2],t+1)
        merk[v]=r;return r
    sp=[e.teile[1][1] for e in m.ein if e.code==STORE and len(e.teile)>1]
    def zurueck(start,grenze):
        M=set();ge=set();st=list(start);speicher=False
        while st:
            v=st.pop()
            if v in ge or k(v) is not None: continue
            ge.add(v)
            if grenze and positiv(v): continue
            e=m.d(v)
            if e is None: continue
            if e.code==BIN:
                if e.typ in F32: M.add(v);st+=[e.teile[0][1],e.teile[1][1]]
                elif e.teile[2][1] in(10,11,12): st+=[e.teile[0][1],e.teile[1][1]]
            elif e.code==SEL: st+=[e.teile[0][1],e.teile[1][1]]
            elif e.code in(UNOP,PHI,INE,EXE,SHU,INV,EXV): st+=e.werte()
            elif e.code==CAST and e.teile[2][1]==11: st.append(e.teile[0][1])
            elif e.code==LOAD and not speicher: speicher=True;st+=sp
            elif e.code==CALL and re.match(r'air\.(fast_)?(fma|fmin|fmax|clamp|saturate|fabs)\.',m.ruf(e)): st+=m.args(e)
        return M
    def produkt(v):
        e=m.d(v)
        if e is not None and e.code==SEL and m.null(e.teile[0][1]):
            q=e.teile[1][1];e=m.d(m.bits(q)) if m.bits(q) is not None else m.d(q)
        return m.istmul(e)
    wu=zurueck([m.args(e)[0] for e in m.ein if e.code==CALL and WURZEL.match(m.ruf(e))],True)
    ga=zurueck([m.args(e)[0] for e in m.ein if e.code==CALL and RUNDEN.match(m.ruf(e))]+[e.teile[0][1] for e in m.ein if e.code==CAST and e.teile[2][1] in(3,4)],False)
    pa={e.wert for e in m.ein if e.code==BIN and e.typ in F32 and e.teile[2][1] in(0,1) and produkt(e.teile[0][1]) and produkt(e.teile[1][1])}
    return wu,ga,pa
def nullzeichen(m):
    """Alle Werte, bei denen es im selben Shader auf das Vorzeichen einer Null (oder auf winzige Zahlen) ankommt. Rueckwaerts von allen Stellen aus, die es auswerten."""
    F32=set(m.f32);k=lambda v:m.konst.get(v);st=[]
    for e in m.ein:
        if e.code==BIN and e.typ in F32 and e.teile[2][1]==4: st.append(e.teile[1][1])
        elif e.code==BIN and e.typ not in F32:
            o=e.teile[2][1];K=[k(v) for v in e.werte()]
            if o==10 and any(q is not None and (q[1]&0xffffffff)==0x80000000 for q in K) or (o in(7,8,9) and K[-1] is not None): st+=e.werte()
        elif e.code==CMP and e.teile[2][1]>=32: st+=e.werte()
        elif e.code==CALL and re.match(r'air\.(fast_)?(rsqrt|copysign|sign|atan2)\.|air\.extract_bits',m.ruf(e)): st+=m.args(e)
    ge=set()
    while st:
        v=st.pop()
        if v in ge: continue
        ge.add(v);e=m.d(v)
        if e is None: continue
        if e.code==BIN:
            o=e.teile[2][1]
            if e.typ in F32 and o in(2,4): st+=[e.teile[0][1],e.teile[1][1]]
            elif e.typ not in F32 and o in(10,11,12): st+=e.werte()
        elif e.code in(SEL,PHI,UNOP,INE,EXE,SHU,INV,EXV): st+=e.werte()
        elif e.code==CAST and e.teile[2][1] in(7,8,11): st.append(e.teile[0][1])
        elif e.code==CALL and re.match(r'air\.(fast_)?(fmin|fmax|clamp|sqrt|floor|ceil|trunc|rint|round|sin)\.|air\.convert\.f\.',m.ruf(e)): st+=m.args(e)
    return ge
def rechne(m,regeln):
    """Wendet die Regeln an; gibt Zaehler zurueck. Ergebnis steht in m.ein (neue Reihenfolge) und m.ersatz."""
    Z=dict(schutz_weg=0,schutz_ergebnis=0,schutz_summe=0,schutz_unnoetig=0,minmax=0,winzig=0,flags=0,faenger=0,bleibt=0)
    E={};nach={};nutz={};pos={id(e):i for i,e in enumerate(m.ein)}
    for e in m.ein:
        for v in e.werte(): nutz.setdefault(v,[]).append(e)
    def neu(nachher,code,teile,typ):
        n=len(m.wt);m.wt.append(('ein',typ));e=Ein(code,teile,n,None,typ);m.defs[n]=e;nach.setdefault(id(nachher),[]).append(e);return n
    f0=next((v for v,k in m.konst.items() if k==(3,0)),None);f32=m.f32[0] if m.f32 else None
    genau=set().union(*heikel(m)) if 'fmas' in regeln else set()     # fmas: diese Werte bleiben genau gerechnet
    stellen={};belegt=set();fest={}     # fest: neue Pruefungen, die den ungeprueften Wert selbst lesen muessen
    if 'schutz' in regeln and f0 is not None:
        for e in m.ein:
            if e.code!=SEL: continue
            w,x,c=[t[1] for t in e.teile[:3]];z=m.klein(c)
            if not z: continue
            z=set(q for q in z if not isinstance(q,tuple)) if all(not isinstance(q,tuple) for q in z) else None
            if not z: continue
            y=m.d(x);ueber=None
            if m.null(w):
                if m.istmul(y): mul=y
                elif m.bits(x) is not None and m.istmul(m.d(m.bits(x))): mul=m.d(m.bits(x));ueber=y
                else: continue
                if z<=set(mul.werte()): stellen[e.wert]=(e,mul,ueber,None)
            elif w in m.konst and y is not None and y.code==BIN and y.teile[2][1] in(0,1) and y.typ in m.f32:   # C ? C : C +- a*b
                a,b=y.werte();k=b if a==w else a if b==w else None
                if k is not None and m.istmul(m.d(k)) and z<=set(m.d(k).werte()) and not(y.teile[2][1]==1 and b==w): stellen[e.wert]=(e,m.d(k),None,y)
        m.stellen=stellen
        fk=lambda v:m.konst[v][1]&0x7fffffff if v in m.konst else None; feste0=lambda mul:'offen' not in regeln and any(fk(v) is not None and fk(v)<MIN for v in mul.werte())
        harm=lambda mul:'offen' in regeln or (lambda a,b:a==b or any(fk(v) is not None and MIN<=fk(v)<0x7f800000 for v in(a,b)))(*mul.werte())
        voll={id(q[1]) for q in stellen.values() if not harm(q[1]) and not feste0(q[1])}           # Produkte, deren Ergebnis spaeter noch geprueft wird
        def nur_schutz(u,n=0):
            """Haengt an u nur die alte Pruefung (|x| < winzig), die gleich wegfaellt?"""
            if n>4: return False
            if m.ruf(u)=='air.fast_fabs.f32' or (u.code==CMP and m.klein(u.wert) is not None) or (m.bin_(u,11) and u.typ==m.i1 and m.klein(u.wert)):
                return all(nur_schutz(w,n+1) for w in nutz.get(u.wert,[]))
            return u.code==SEL and u.wert in stellen and u.teile[2][1]!=u.teile[1][1]
        def pos(k,null): q=m.konst.get(k);return q is not None and q[0]==3 and not q[1]>>31 and (null or q[1]!=0) and q[1]<=0x7f800000
        def schluckt(u,v):
            """Kommt bei u mit NaN dasselbe heraus wie mit 0?"""
            if m.ruf(u)=='air.fast_saturate.f32': return True
            if m.ruf(u)=='air.fast_fmax.f32': x,y=m.args(u);return (x==v and pos(y,True)) or (y==v and pos(x,True))
            if u.code==BIN and id(u) in voll: return True
            if u.code==CMP and m.wt[v][1] in m.f32:
                x,y,q=u.teile[0][1],u.teile[1][1],u.teile[2][1]
                return (x==v and ((q==2 and pos(y,True)) or (q==3 and pos(y,False)))) or (y==v and ((q==4 and pos(x,True)) or (q==5 and pos(x,False))))
            if u.code==SEL and u.teile[0][1]==v and u.teile[1][1]!=v:
                k=m.d(u.teile[2][1]);return k is not None and k.code==CMP and v in k.werte() and schluckt(k,v)
            return False
        for v,(e,mul,ueber,summe) in stellen.items():
            if feste0(mul): E[v]=e.teile[0][1];Z['feste_null']=Z.get('feste_null',0)+1;continue      # x mal feste 0: immer 0, auch bei x = unendlich
            harmlos=harm(mul);plus=mul.wert in getattr(m,'plusnull',()) and summe is None and mul.teile[0][1]!=mul.teile[1][1]
            if plus:                                         # -0 wird wieder +0; das addierte +0 traegt kein Flag, der Uebersetzer darf es nicht streichen
                r=neu(e,BIN,[('t',mul.wert),('v',f0),('x',0)],f32);Z['null']=Z.get('null',0)+1
                if not harmlos: o=neu(e,CMP,[('t',r),('v',r),('x',8)],m.i1);r=neu(e,SEL,[('t',f0),('v',r),('t',o)],f32);Z['schutz_ergebnis']+=1
                else: Z['schutz_weg']+=1
                E[v]=neu(e,CAST,[('t',r),('x',ueber.typ),('x',11)],ueber.typ) if ueber else r;continue
            if summe is not None:
                if harmlos: E[v]=summe.wert;Z['schutz_weg']+=1
                else:
                    r=summe.wert;o=neu(e,CMP,[('t',r),('v',r),('x',8)],m.i1);E[v]=neu(e,SEL,[('t',e.teile[0][1]),('v',r),('t',o)],e.typ);Z['schutz_ergebnis']+=1
                continue
            ziel=ueber.wert if ueber else mul.wert
            if harmlos: E[v]=ziel;Z['schutz_weg']+=1;continue
            N=[u for u in nutz.get(v,[]) if not nur_schutz(u)]
            if not ueber and all(schluckt(u,v) for u in N): E[v]=ziel;Z['schutz_unnoetig']+=1;continue
            # genau eine Addition: erst nach ihr pruefen, dann darf beides zu einem Befehl verschmelzen
            if ('fma' in regeln or ('fmas' in regeln and len(N)==1 and N[0].wert not in genau)) and not ueber and len(N)==1 and N[0].code==BIN and N[0].teile[2][1] in(0,1) and N[0].typ in m.f32 and N[0].werte().count(v)==1 and id(N[0]) not in belegt:
                u=N[0];p,q=u.werte();gegen=q if p==v else p
                if not(u.teile[2][1]==1 and p==v):
                    belegt.add(id(u));u.teile=[(t[0],mul.wert)+tuple(t[2:]) if t[0]!='x' and t[1]==v else t for t in u.teile];u.neu=True
                    r=u.wert;o=neu(u,CMP,[('t',r),('v',r),('x',8)],m.i1);s=neu(u,SEL,[('t',gegen),('v',r),('t',o)],u.typ);E[r]=s;fest[o]=r;fest[s]=r;Z['schutz_summe']+=1;continue
            o=neu(e,CMP,[('t',mul.wert),('v',mul.wert),('x',8)],m.i1);s=neu(e,SEL,[('t',f0),('v',mul.wert),('t',o)],f32)
            if ueber: s=neu(e,CAST,[('t',s),('x',ueber.typ),('x',11)],ueber.typ)
            E[v]=s;Z['schutz_ergebnis']+=1
    if 'minmax' in regeln:
        for e in m.ein:
            if e.code!=SEL or e.wert in E: continue
            w,x,c=[t[1] for t in e.teile[:3]];z=m.klein(c)
            if not z or len(z)!=1 or isinstance(z[0],tuple): continue
            if x in getattr(m,'plusnull',()): Z['null_minmax']=Z.get('null_minmax',0)+1;continue
            y=m.d(x);wb=m.bits(w);W=m.d(wb) if wb is not None else m.d(w)
            if m.ruf(y) in('air.fast_fmax.f32','air.fast_fmin.f32') and wb is not None and (m.bin_(W,10) or m.bin_(W,11)): E[e.wert]=x;Z['minmax']+=1
            elif m.bin_(W,10) and any(m.konst.get(t)==(7,-(1<<31)) for t in W.werte()):
                quelle=next(t for t in W.werte() if m.konst.get(t)!=(7,-(1<<31)))
                if wb is None and quelle==x and m.bits(x)==z[0]: E[e.wert]=x;Z['winzig']+=1
                elif wb is not None and x==z[0] and m.bits(quelle)==x: E[e.wert]=x;Z['winzig']+=1
    if 'fma' in regeln:
        for e in m.ein:
            if e.code==BIN and e.typ in m.f32 and e.teile[2][1] in(0,1,2,4):
                f=40 if e.teile[2][1]!=4 else 120;alt=e.teile[3][1] if len(e.teile)>3 else 0;e.teile=e.teile[:3]+[('x',alt|f)];e.neu=True;Z['flags']+=1
    if 'fmas' in regeln:                                     # wie fma, aber nur, wo es nachweisbar keine Untergrenze, Adresse oder Differenz zweier Produkte trifft
        for e in m.ein:
            if e.code!=BIN or e.typ not in m.f32: continue
            o=e.teile[2][1];f=40 if o in(0,1,2) else 80 if o==4 and m.konst.get(e.teile[0][1])==(3,0x3f800000) else 0
            if not f: continue
            if e.wert in genau: Z['genau']=Z.get('genau',0)+1;continue
            alt=e.teile[3][1] if len(e.teile)>3 else 0;e.teile=e.teile[:3]+[('x',alt|f)];e.neu=True;Z['flags']+=1
    if 'kehrwert' in regeln:                                 # nur 1/x (v_rcp_f32): dort rechnet auch die Konsole genaehert, wir bisher exakt
        for e in m.ein:
            if e.code==BIN and e.typ in m.f32 and e.teile[2][1]==4 and m.konst.get(e.teile[0][1])==(3,0x3f800000):
                alt=e.teile[3][1] if len(e.teile)>3 else 0;e.teile=e.teile[:3]+[('x',alt|80)];e.neu=True;Z['kehrwert']=Z.get('kehrwert',0)+1
    if 'faenger' in regeln and f0 is not None:
        def baue(v,vor):   # Kette aus insertelement: jeden einzelnen Wert pruefen
            e=m.d(v)
            if e is None or e.code!=INE: return
            baue(e.teile[0][1],vor);k=e.teile[1][1]
            if k in m.konst or not m.ist_f32(k) or m.d(k) is None or (id(e) in fertig): return
            fertig.add(id(e));o=neu(vorher(e),CMP,[('t',k),('v',k),('x',8)],m.i1);s=neu(vorher(e),SEL,[('t',f0),('v',k),('t',o)],f32);e.teile[1]=('v',s);e.neu=True;Z['faenger']+=1
        fertig=set()
        def vorher(e): return m.ein[pos[id(e)]-1]
        for e in m.ein:
            if e.code==CALL and m.ruf(e).startswith('air.write_texture'):
                for a in m.args(e): baue(a,e)
    def ziel(v,ausser=None):
        n=0
        while v in E and v!=ausser and n<60: v=E[v];n+=1
        return v
    L=[]
    for e in m.ein: L.append(e);L+=nach.get(id(e),[])
    for e in L:
        roh=fest.get(e.wert)
        T=[(t[0],ziel(t[1],roh))+tuple(t[2:]) if t[0] in('t','v','s') else t for t in e.teile]
        if T!=e.teile: e.teile=T;e.neu=True
    # tote Anweisungen weglassen (nur reine Rechenbefehle)
    rein={BIN,CAST,SEL,EXE,INE,SHU,CMP,EXV,INV,UNOP,GEP,PHI,58}
    lebt=set();st=[]
    for e in L:
        if not(e.code in rein or (e.code==CALL and re.match(r'air\.(fast_|fma\.)',m.ruf(e)))): lebt.add(id(e));st+=[v for v in e.werte()]
    while st:
        v=st.pop();e=m.defs.get(v)
        if e is not None and id(e) not in lebt: lebt.add(id(e));st+=e.werte()
    Z['vorher']=len(m.ein);m.ein=[e for e in L if id(e) in lebt];Z['nachher']=len(m.ein);return Z
def schreibe(m,bc):
    """Baut den Bitcode mit den geaenderten Anweisungen neu (Wertnummern, VSTOFFSET)."""
    nr={i:i for i in range(m.basis)};n=m.basis
    for e in m.ein:
        if e.wert is not None: nr[e.wert]=n;n+=1
    R=[];n=m.basis
    for e in m.ein:
        o=[]
        for t in e.teile:
            if t[0] in('x','a'): o.append(t[1]);continue
            r=n-nr[t[1]]
            if t[0]=='s': o.append((r<<1) if r>=0 else ((-r)<<1|1));continue
            o.append(r&0xffffffff)
            if t[0]=='t' and r<=0: o.append(t[2] if len(t)>2 else m.wt[t[1]][1])
        if e.satz is not None and not e.neu and len(o)==len(e.satz.ops): s=bs.Satz(e.satz.abk,e.code,o)
        else: s=bs.Satz(3,e.code,o)
        R.append(s)
        if e.wert is not None: n+=1
    neueid={m.alteid[id(e)]:i for i,e in enumerate(e for e in m.ein if e.code not in m.ZAEHLT_NICHT) if id(e) in m.alteid};H=[]
    for t in m.hinten:                                       # Anhaenge nennen ihre Anweisung mit laufender Nummer: umnummerieren
        if t.nr==16:
            q=bs.Block(16,t.breite);q.abk=t.abk
            for s in t.teile:
                if isinstance(s,bs.Satz) and s.code==11 and len(s.ops)%2:
                    if s.ops[0] not in neueid: continue
                    s=bs.Satz(s.abk,s.code,[neueid[s.ops[0]]]+s.ops[1:],s.blob)
                q.teile.append(s)
            t=q
        H.append(t)
    F=m.F;alt=F.teile;F.teile=m.rahmen+R+H;vst=next(t for t in m.mod.teile if isinstance(t,bs.Satz) and t.code==13)
    o=bs.schreibe(m.W);V=[t for t in m.mod.teile if isinstance(t,bs.Block) and t.nr==14][-1]
    if len(m.kerne)>1:                                       # weitere Funktionen rutschen mit: ihre Lage steht im Namensverzeichnis am Ende
        lage={v:b.lage-1-(m.W[0].lage-2) for v,b in zip(m.rumpf,m.kerne)};anders=0
        for s in V.teile:
            if isinstance(s,bs.Satz) and s.code==3 and s.ops[0] in lage and s.ops[1]!=lage[s.ops[0]]: s.ops[1]=lage[s.ops[0]];anders=1
        if anders: o=bs.schreibe(m.W)
    bs.setze32(o,vst,V.lage-1-(m.W[0].lage-2));roh=bs.bytes_(o);F.teile=alt;return ib.huelle(roh,struct.unpack('<I',bc[16:20])[0])
def nan_marke(m):
    """Benutzt der Shader NaN absichtlich als Markierung, und kann diese Marke eine Multiplikation erreichen? Dann wuerde die Regel "schutz" die Marke zu 0 machen."""
    K={v for v,k in m.konst.items() if (k[0]==3 and (k[1]&0x7fffffff)>0x7f800000) or (k[0]==7 and k[1]&0xffffffff in(0x7fc00000,0xffc00000))}
    if not K: return False
    U={}
    for e in m.ein:
        for v in e.werte(): U.setdefault(v,[]).append(e)
    S=set(K);L=list(K)
    while L:
        for e in U.get(L.pop(),[]):
            if m.istmul(e): return True
            if e.wert is not None and e.wert not in S and e.code in(SEL,PHI,CAST,BIN,UNOP,INE,EXE,INV,EXV,SHU): S.add(e.wert);L.append(e.wert)
    return False
def schreibt_puffer(m):
    """Schreibt der Shader in einen Puffer (Geometrie, Listen, Zaehler, Aufrufzahlen)? Reine Bildshader schreiben nur in Texturen oder Ausgabefarben."""
    def raum(v,n=0):                                         # Adressraum des Zeigers: 1 = Speicher der GPU (Puffer), 3 = Gruppenspeicher, 0 = lokal
        q=m.wt[v];e=m.d(v)
        if q[0]=='global': return 3
        if e is not None and e.code==GEP: return raum(e.teile[2][1],n+1)
        if e is not None and e.code==19: return 0
        if q[1] is not None and q[1]>=0 and m.typen[q[1]][0]==8: return m.typen[q[1]][1][1]
        return -1                                            # unbekannt: vorsichtshalber wie Puffer
    for e in m.ein:
        if e.code in(STORE,59,46) and raum(e.teile[0][1]) in(1,-1): return True
        if e.code==CALL:
            r=m.ruf(e)
            if ('atomic' in r and '.global' in r) or ('write' in r and 'buffer' in r) or r.startswith(('llvm.memcpy','llvm.memset','llvm.memmove')): return True
    return False
def wandle(pfad,regeln):
    K,L=ib.lies(pfad);bc=ib.bitcode(L);m=Modul(bc);R=set(regeln)
    if 'bild' in R:                                          # nur Shader, die reine Bildpunkte rechnen; alle anderen bleiben Byte fuer Byte gleich
        R-={'bild'}
        if schreibt_puffer(m): return open(pfad,'rb').read(),dict(puffer=1)
    puffer=0
    if 'bildk' in R:                                         # wie bild, aber wer Puffer schreibt, bekommt wenigstens die Regel kehrwert
        R-={'bildk'}
        if schreibt_puffer(m): R&={'kehrwert'};puffer=1
    if 'fmas' in R and schreibt_puffer(m): R-={'fmas'}       # Geometrie, Listen und Zaehler nie anders runden
    marke='schutz' in R and nan_marke(m)
    if marke: R-={'schutz'}                                  # dort bleibt der alte Schutz an beiden Faktoren
    if 'null' in R:
        if 'schutz' in R: v=Modul(bc);rechne(v,R-{'null'});m.plusnull=nullzeichen(v)     # erst probeweise umbauen, dann sehen, wessen Vorzeichen noch zaehlt
        R-={'null'}
    Z=rechne(m,R);Z['nan_marke']=int(marke);Z['puffer']=puffer;return ib.setze(K,L,schreibe(m,bc)),Z
