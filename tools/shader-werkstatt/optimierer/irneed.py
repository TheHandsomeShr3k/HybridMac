# SPDX-License-Identifier: GPL-3.0-or-later
"""irneed.py: "nie gelesene alte Werte" weglassen, direkt an der uebersetzten Shaderdatei (.ir), auch ueber Blockgrenzen.

Unser Uebersetzer schreibt jeden bedingten Konsolenbefehl als  neu = Bedingung ? Ergebnis : alter Wert.  Wird  neu  nur dort beobachtet, wo die Bedingung
gilt, ist der alte Wert ueberfluessig: die Auswahl entfaellt, und was nur fuer den alten Wert gerechnet wurde, gleich mit.
Es aendert sich keine Zahl, die irgendwo ankommt. "Beobachtet" heisst: gespeichert, geschrieben, als Adresse, Koordinate, Index, Griff, Teiler, Sprung- oder
Atomwert benutzt, oder in einen Befehl mit Wirkung auf andere Bahnen (Ableitung, simd, quad) gesteckt. Dort zaehlt nur, was der Block selbst garantiert.

Verfahren: fuer jeden Wert die Menge der Bedingungen, die an JEDER Beobachtung gelten (groesster Fixpunkt, rueckwaerts). Bedingungen wandern ueber eine
Schleifen- oder Verzweigungsgrenze (phi) nur mit, wenn ihre Berechnung den Block streng beherrscht: dann ist es dieselbe Ausfuehrung."""
import sys,re,collections
import irbau as ib
from irexakt3 import Modul
from irlocker import schreibe,BIN,CAST,GEP,SEL,EXE,INE,SHU,CMP,RET,BR,SWI,PHI,LOAD,STORE,CALL,EXV,INV,UNOP
FREEZE,UNR=58,15
REIN={CAST,SEL,EXE,INE,SHU,CMP,EXV,INV,UNOP,GEP,FREEZE}
RUF=re.compile(r'(air\.(fast_)?(fabs|fmin|fmax|fma|saturate|clamp|floor|ceil|trunc|rint|round|fract|sqrt|rsqrt|exp|exp2|exp10|log|log2|log10|pow|powr|sin|cos|sincos|tan|asin|acos|atan|atan2|sinh|cosh|tanh|sign|step|mix|copysign|ldexp|fmod|dot|convert|extract_bits|insert_bits|clz|ctz|popcount|reverse_bits|min|max|abs|abs_diff|mul_hi|mad_hi|rotate|unpack|pack|isnan|isinf|isfinite|all|any)\.|llvm\.(umin|umax|smin|smax|fshl|fshr|ctpop|ctlz|cttz|bswap|bitreverse|abs)\.)')
def rein(m,e):
    """ohne Wirkung und ohne moegliche Falle, darf also mit beliebigen Eingaben gerechnet werden, solange das Ergebnis keiner ansieht"""
    if e.code in REIN: return True
    if e.code==BIN: return e.typ in m.f32 or m.typen[e.typ][0] in(3,10,12) and not _ganzdiv(m,e) or not _ganzdiv(m,e)
    if e.code==CALL: return bool(RUF.match(m.ruf(e)))
    return False
def _ganzdiv(m,e):
    """ganzzahlige Division oder Rest: Teiler 0 waere eine Falle fuer den Uebersetzer"""
    t=m.typen[e.typ];t=m.typen[t[1][1]] if t[0]==12 else t;return e.code==BIN and t[0]==7 and e.teile[2][1] in(3,4,5,6)
class Fluss:
    def __init__(f,m):
        f.m=m;f.blk={};f.enden=[];b=0;f.ein=m.ein
        for e in m.ein:
            f.blk[id(e)]=b
            if e.code in(BR,SWI,RET,UNR): f.enden.append(e);b+=1
        N=f.N=len(f.enden);f.nach=[[] for _ in range(N)];f.bed=[None]*N
        for i,e in enumerate(f.enden):
            x=[t[1] for t in e.teile if t[0]=='x']
            if e.code==BR:
                f.nach[i]=list(dict.fromkeys(x[:2]))
                if len(x)>=2 and x[0]!=x[1]: f.bed[i]=(e.werte()[0],x[0],x[1])
            elif e.code==SWI: f.nach[i]=list(dict.fromkeys(t[1] for k,t in enumerate(e.teile) if k>=2 and k%2==0))
        assert all(0<=j<N for L in f.nach for j in L)
        f.vor=[[] for _ in range(N)]
        for i,L in enumerate(f.nach):
            for j in L: f.vor[j].append(i)
        ordn=[];ges=[0]*N;ges[0]=1;st=[(0,iter(f.nach[0]))]
        while st:
            i,it=st[-1]
            for j in it:
                if not ges[j]: ges[j]=1;st.append((j,iter(f.nach[j])));break
            else: ordn.append(i);st.pop()
        f.rpo=ordn[::-1];f.pos={k:i for i,k in enumerate(f.rpo)};d=f.idom={0:0};neu=True
        while neu:
            neu=False
            for k in f.rpo[1:]:
                a=None
                for p in f.vor[k]:
                    if p not in d: continue
                    if a is None: a=p;continue
                    x=p
                    while a!=x:
                        while f.pos[a]>f.pos[x]: a=d[a]
                        while f.pos[x]>f.pos[a]: x=d[x]
                if d.get(k)!=a: d[k]=a;neu=True
        f.ort={e.wert:f.blk[id(e)] for e in m.ein if e.wert is not None};f.merk={}
        f.wache=[None]*N
        for k in f.rpo:
            if k==0: f.wache[k]=frozenset();continue
            p=d[k];S=f.wache[p];b=f.bed[p]
            if b and f.vor[k]==[p] and b[0] in f.ort:
                if b[1]==k: S=S|f.folge(b[0],1)
                elif b[2]==k: S=S|f.folge(b[0],0)
            f.wache[k]=S
    def dom(f,a,b):
        while f.pos[b]>f.pos[a]: b=f.idom[b]
        return a==b
    def fest(f,v):
        q=f.m.konst.get(v);return None if q is None or q[0]!=7 or f.m.wt[v][1]!=f.m.i1 else int(q[1]!=0)
    def folge(f,c,w):
        """alles, was aus  c == w  sicher folgt (nur Verknuepfungen einzelner Bits)"""
        s=(c,w)
        if s in f.merk: return f.merk[s]
        R={s};f.merk[s]=frozenset(R);m=f.m;e=m.d(c)
        if e is not None and e.typ==m.i1:
            if e.code==BIN:
                o=e.teile[2][1];a,b=e.teile[0][1],e.teile[1][1]
                if o==10 and w or o==11 and not w:
                    for x in(a,b):
                        if x in f.ort: R|=f.folge(x,w)
                elif o==12:
                    for x,y in((a,b),(b,a)):
                        if f.fest(y) is not None and x in f.ort: R|=f.folge(x,w^f.fest(y))
            elif e.code==SEL:
                a,b,q=e.teile[0][1],e.teile[1][1],e.teile[2][1]
                if w and f.fest(b)==0: R|=(f.folge(q,1) if q in f.ort else frozenset())|(f.folge(a,1) if a in f.ort else frozenset())
                if not w and f.fest(a)==1: R|=(f.folge(q,0) if q in f.ort else frozenset())|(f.folge(b,0) if b in f.ort else frozenset())
                if w and f.fest(a)==0: R|=(f.folge(q,0) if q in f.ort else frozenset())|(f.folge(b,1) if b in f.ort else frozenset())
                if not w and f.fest(b)==1: R|=(f.folge(q,1) if q in f.ort else frozenset())|(f.folge(a,0) if a in f.ort else frozenset())
            elif e.code==PHI:                                    # c==w: nur ueber Wege hierher gekommen, die w liefern koennen; was auf ALLEN diesen Wegen gilt, gilt
                T=e.teile;b=f.blk[id(e)];X=None
                for i in range(1,len(T)-1,2):
                    if T[i][0]!='s': continue
                    v,p=T[i][1],T[i+1][1]
                    if f.fest(v)==1-w or p not in f.pos: continue
                    if f.wache[p] is None: X=None;break           # Rueckweg einer Schleife, noch nicht berechnet: nichts behaupten
                    Y=f.kante(p,b)|(f.folge(v,w) if v in f.ort else frozenset());X=Y if X is None else X&Y
                    if not X: break
                if X: R|={(x,y) for x,y in X if f.ort[x]!=b and f.dom(f.ort[x],b)}
        f.merk[s]=frozenset(R);return f.merk[s]
    def kante(f,p,k):
        S=f.wache[p];b=f.bed[p]
        if b and b[0] in f.ort: S=S|f.folge(b[0],1 if b[1]==k else 0)
        return S
def bedarf(m,f):
    """je Wert: Bedingungen, die an jeder Beobachtung gelten; None = wird nie beobachtet"""
    ort=f.ort;D={v:None for v in ort};erreicht=set(f.rpo);N=collections.defaultdict(list)
    for e in m.ein:
        if f.blk[id(e)] not in erreicht: continue
        for v in dict.fromkeys(e.werte()):
            if v in ort: N[v].append(e)
    R={id(e):rein(m,e) for e in m.ein};fz={}
    def ueber(S,k):
        q=(S,k)
        if q not in fz: fz[q]=frozenset(x for x in S if ort[x[0]]!=k and f.dom(ort[x[0]],k))
        return fz[q]
    def einer(v):
        neu=None
        for u in N[v]:
            k=f.blk[id(u)]
            if u.code==PHI:
                du=D[u.wert]
                if du is None: continue
                du=ueber(du,k);T=u.teile;Q=[du|f.kante(T[i+1][1],k) for i in range(1,len(T)-1,2) if T[i][0]=='s' and T[i][1]==v]
            elif u.wert is not None and R[id(u)]:
                du=D[u.wert]
                if du is None: continue
                g=du|f.wache[k]
                if u.code==SEL and u.teile[2][1] in ort and m.wt[u.teile[2][1]][1]==m.i1:
                    c=u.teile[2][1];Q=[]
                    if c==v: Q.append(g)
                    if u.teile[0][1]==v: Q.append(g|f.folge(c,1))
                    if u.teile[1][1]==v: Q.append(g|f.folge(c,0))
                else: Q=[g]
            else: Q=[f.wache[k]]
            for s in Q: neu=s if neu is None else neu&s
            if neu is not None and not neu: return neu
        return neu
    L=[e for e in m.ein if e.wert is not None and f.blk[id(e)] in erreicht];ab={e.wert:e for e in L}
    st=collections.deque(reversed(L));drin={e.wert for e in L};n=0
    while st:
        e=st.popleft();v=e.wert;drin.discard(v);s=einer(v);n+=1
        if s!=D[v]:
            D[v]=s
            if R[id(e)] or e.code==PHI:
                for x in e.werte():
                    if x in ab and x not in drin: drin.add(x);st.append(ab[x])
    return D
def need(m):
    Z=collections.Counter()
    if m.i1 is None: return Z
    f=Fluss(m);D=bedarf(m,f);E={};er=set(f.rpo)
    for e in m.ein:
        if e.code!=SEL or f.blk[id(e)] not in er: continue
        Z['auswahl']+=1;c=e.teile[2][1];S=D[e.wert]
        if S is None or c not in f.ort or m.wt[c][1]!=m.i1: continue
        if (c,1) in S: E[e.wert]=e.teile[0][1];Z['weg']+=1
        elif (c,0) in S: E[e.wert]=e.teile[1][1];Z['weg']+=1
    if not E: return Z
    def ziel(v):
        while v in E: v=E[v]
        return v
    for e in m.ein:
        T=[(t[0],ziel(t[1]))+tuple(t[2:]) if t[0] in('t','v','s') else t for t in e.teile]
        if T!=e.teile: e.teile=T;e.neu=True
    lebt=set();st=[];frei={BIN,CAST,SEL,EXE,INE,SHU,CMP,EXV,INV,UNOP,GEP,PHI,FREEZE}
    for e in m.ein:
        if not(e.code in frei or (e.code==CALL and RUF.match(m.ruf(e)))): lebt.add(id(e));st+=e.werte()
    while st:
        e=m.defs.get(st.pop())
        if e is not None and id(e) not in lebt: lebt.add(id(e));st+=e.werte()
    Z['vorher']=len(m.ein);m.ein=[e for e in m.ein if id(e) in lebt];Z['nachher']=len(m.ein);return Z
def wandle(q):
    if isinstance(q,(bytes,bytearray)): i=q.find(b'MTLB');K,L=q[:i],q[i:]
    else: K,L=ib.lies(q)
    bc=ib.bitcode(L);m=Modul(bc);Z=need(m);return (ib.setze(K,L,schreibe(m,bc)) if Z['weg'] else K+L),Z
if __name__=='__main__':
    b,Z=wandle(sys.argv[1]);print(dict(Z))
    if len(sys.argv)>2: open(sys.argv[2],'wb').write(b)
