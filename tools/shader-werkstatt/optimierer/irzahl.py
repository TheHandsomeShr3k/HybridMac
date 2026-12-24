# SPDX-License-Identifier: GPL-3.0-or-later
"""irzahl.py: Mesh-Shader im Metal-Cache (.ir): genaue Dreieckszahl statt fest 128.

Unsere Uebersetzung meldet bei JEDER Gruppe 128 Dreiecke an und legt vorher in jedes ein leeres Dreieck (0,0,0). Die echte Zahl N steht im Kopf der
Gruppe und wird vom Shader sowieso gelesen: Eine Spur i schreibt ihr Dreieck nur, wenn i < N ist. Die GPU muss trotzdem 128 Dreiecke annehmen.
Der Umbau verschiebt nur den Aufruf  set_primitive_count  hinter die Berechnung von N und meldet N an. Alles andere bleibt Bit fuer Bit gleich.

Beweis je Shader (fehlt ein Punkt, bleibt die Datei unveraendert):
  1. genau ein Aufruf set_primitive_count, mit fester Zahl K (hier immer 128)
  2. jeder Aufruf set_index schreibt nur ins eigene Dreieck: Platz = 3*Spur + 0, 1 oder 2 (fuer alle 128 Spuren ausgerechnet)
  3. jedes echte (nicht leere) Schreiben steht hinter einer Bedingung  Spur < N ; die Spurseite wird fuer alle 128 Spuren ausgerechnet und muss die Spur selbst sein
  4. N ist fuer die ganze Gruppe gleich: haengt nur an Festwerten, Gruppennummer und Puffern, die an gleicher Stelle gelesen werden
  5. N steht in einem Block, durch den jede Spur kommt (sonst haette die Gruppe keine sichere Zahl)
  6. N ist hoechstens K: ueber die Bits bewiesen, sonst wird min(N, K) gerechnet

Zweite Form ("gepackt", nur mit gepackt=True): Der Shader legt mehrere Kopien einer kleinen Gruppe zusammen. Dort holt jede Welle (32 Spuren) N mit
simd_broadcast_first von ihrer ersten Spur; Punkt 4 laesst sich dann nicht allein aus dem Shader beweisen. Es gilt aber die Regel der Konsole: Eine
Welle meldet die Zahl der Dreiecke fuer die ganze Gruppe an, und alle Wellen zusammen muessen genau so viele ausgeben. Also muss N in allen Wellen gleich
sein, sonst liefe der Shader schon auf der Konsole nicht. Diese Dateien werden getrennt gezaehlt (form='gepackt').
"""
import sys,re,struct,json,collections
from pathlib import Path
import irbau as ib,bitstrom as bs
from irexakt3 import Modul,raum
from irlocker import Ein,schreibe,BIN,CAST,GEP,SEL,EXE,INE,SHU,CMP,RET,BR,SWI,PHI,LOAD,STORE,CALL,EXV,INV,UNOP
SPUREN=128;B32=0xffffffff
GLEICH_ARG={'air.threadgroup_position_in_grid','air.threadgroups_per_grid','air.indirect_buffer','air.buffer','air.threads_per_threadgroup','air.mesh','air.threads_per_simdgroup','air.simdgroups_per_threadgroup'}
SPUR_ARG={'air.thread_index_in_threadgroup'}
REIN=re.compile(r'air\.(fast_)?(popcount|reverse_bits|extract_bits|insert_bits|clz|ctz|fma|fabs|fmin|fmax|min|max|saturate|clamp|sqrt|rsqrt|floor|ceil|trunc|rint|fract|convert|abs|mul_hi|mad|unpack|pack|exp2|log2|sin|cos|sign|simd_broadcast_first)\b|llvm\.(umin|umax|smin|smax|usub\.sat|uadd\.sat|ssub\.sat|sadd\.sat|abs|fshl|fshr|ctpop|cttz|ctlz|bitreverse|bswap|fabs|fma)')
LESEN=re.compile(r'air\.read_(texture_buffer_1d|buffer)\b')          # reines Lesen: gleicher Puffer und gleiche Stelle ergibt gleichen Wert
class Nein(Exception): pass
def rollen(roh):
    """Rolle jedes Arguments aus den Metadaten (air.mesh)"""
    t=ib.text(roh);z=dict(re.findall(r'^(!\d+) = (.*)$',t,re.M));k=re.search(r'^!air\.mesh = !\{(!\d+)\}',t,re.M)
    if not k: raise Nein('kein Mesh')
    teile=re.findall(r'!\d+',z[k[1]]);R={}
    for a in re.findall(r'!\d+',z[teile[1]]):
        q=re.match(r'!\{i32 (\d+), !"([^"]+)"',z[a])
        if q: R[int(q[1])]=q[2]
    return R,t
class Sicht:
    def __init__(s,m,rolle):
        s.m=m;s.rolle=rolle;s.arg0=next(i for i,w in enumerate(m.wt) if w[0]=='arg');s.spur={}
        s.B=[];von=0
        for i,e in enumerate(m.ein):
            if e.code in(BR,SWI,RET,15): s.B.append((von,i));von=i+1
        s.blk={}
        for b,(a,z) in enumerate(s.B):
            for i in range(a,z+1): s.blk[id(m.ein[i])]=b
        n=len(s.B);s.nach=[[] for _ in range(n)];s.vor=[[] for _ in range(n)]
        for b,(a,z) in enumerate(s.B):
            e=m.ein[z]
            if e.code==BR: q=[t[1] for t in e.teile if t[0]=='x'][:2]
            elif e.code==SWI: q=[e.teile[2][1]]+[t[1] for t in e.teile[4::2]]
            else: q=[]
            s.nach[b]=list(dict.fromkeys(q))
            for x in s.nach[b]: s.vor[x].append(b)
        s.dom=s._dom(range(n),s.vor,[0]);ende=[b for b in range(n) if not s.nach[b]];s.pdom=s._dom(range(n),s.nach,ende);s.memo={};s.lm={};s.aktiv=set()
    def _dom(s,K,vor,wurzeln):
        K=list(K);alle=set(K);D={k:({k} if k in wurzeln else set(alle)) for k in K};neu=True
        while neu:
            neu=False
            for k in K:
                if k in wurzeln: continue
                v=[D[p] for p in vor[k]];x=(set.intersection(*v) if v else set())|{k}
                if x!=D[k]: D[k]=x;neu=True
        return D
    def idom(s,b):
        c=s.dom[b]-{b}
        return max(c,key=lambda x:len(s.dom[x])) if c else None
    def breite(s,v):
        q=s.m.wt[v][1];t=s.m.typen[q] if q is not None and q>=0 else (0,0);return t[1][0] if t[0]==7 else None
    # ---- Wert fuer alle 128 Spuren ausrechnen (nur wenn er allein an der Spur haengt)
    def spurwert(s,v):
        if v in s.lm: return s.lm[v]
        s.lm[v]=None;r=s._spurwert(v);s.lm[v]=r;return r
    def _spurwert(s,v):
        m=s.m;q=m.wt[v];w=s.breite(v)
        if q[0]=='konst':
            k=m.konst.get(v)
            return [k[1]&((1<<w)-1)]*SPUREN if k and k[0]==7 and w else None
        if q[0]=='arg': return list(range(SPUREN)) if s.rolle.get(v-s.arg0) in SPUR_ARG else None
        e=m.d(v)
        if e is None or w is None: return None
        M=(1<<w)-1;S=lambda x,b: x-(1<<b) if x>>(b-1)&1 else x
        if e.code==BIN:
            a,b=s.spurwert(e.teile[0][1]),s.spurwert(e.teile[1][1]);o=e.teile[2][1]
            if a is None or b is None: return None
            f={0:lambda x,y:x+y,1:lambda x,y:x-y,2:lambda x,y:x*y,7:lambda x,y:x<<y if y<w else None,8:lambda x,y:x>>y if y<w else None,9:lambda x,y:S(x,w)>>y if y<w else None,10:lambda x,y:x&y,11:lambda x,y:x|y,12:lambda x,y:x^y,3:lambda x,y:x//y if y else None,5:lambda x,y:x%y if y else None}.get(o)
            if not f: return None
            r=[f(x,y) for x,y in zip(a,b)];return None if None in r else [x&M for x in r]
        if e.code==CAST:
            a=s.spurwert(e.teile[0][1]);o=e.teile[2][1];wa=s.breite(e.teile[0][1])
            if a is None or not wa or o not in(0,1,2): return None
            return [(S(x,wa) if o==2 else x)&M for x in a]
        if e.code==SEL:
            a,b,c=(s.spurwert(e.teile[k][1]) for k in(0,1,2))
            return None if a is None or b is None or c is None else [x if z else y for x,y,z in zip(a,b,c)]
        if e.code==CMP:
            a,b=s.spurwert(e.teile[0][1]),s.spurwert(e.teile[1][1]);wa=s.breite(e.teile[0][1])
            if a is None or b is None or not wa: return None
            return [int(vergl(e.teile[2][1],x,y,wa)) for x,y in zip(a,b)]
        if e.code==CALL:
            r=m.ruf(e);A=[s.spurwert(x) for x in m.args(e)]
            if any(x is None for x in A): return None
            f=None
            if re.match(r'(air\.popcount|llvm\.ctpop)\.i',r): f=lambda x: bin(x).count('1')
            elif r.startswith('air.extract_bits.u.i'): f=lambda x,o,n: (x>>o)&((1<<n)-1) if o+n<=w else None
            elif r.startswith(('air.reverse_bits.i','llvm.bitreverse.i')): f=lambda x: int(format(x,'0%db'%w)[::-1],2)
            elif re.match(r'(llvm\.umin|air\.min\.u)\.i',r): f=min
            elif re.match(r'(llvm\.umax|air\.max\.u)\.i',r): f=max
            elif r.startswith('llvm.smax.i'): f=lambda x,y: x if S(x,w)>S(y,w) else y
            elif r.startswith('llvm.smin.i'): f=lambda x,y: x if S(x,w)<S(y,w) else y
            elif r.startswith('llvm.usub.sat.i'): f=lambda x,y: max(0,x-y)
            if not f: return None
            r=[f(*z) for z in zip(*A)];return None if None in r else [x&M for x in r]
        return None
    # ---- gleich fuer die ganze Gruppe?
    def gleich(s,v):
        if v in s.memo: return s.memo[v]
        if v in s.aktiv: return True                         # Schleife: gilt, wenn alles Uebrige gleich ist (die Zusage wird unten ueber die Verzweigungen geprueft)
        s.aktiv.add(v);r=s._gleich(v);s.aktiv.discard(v)
        if not s.aktiv or not r: s.memo[v]=r
        return r
    def _gleich(s,v):
        m=s.m;q=m.wt[v]
        if q[0]=='konst': return True
        if q[0]=='arg': return s.rolle.get(v-s.arg0) in GLEICH_ARG
        if q[0] in('global','fn','alias'): return q[0]!='global'
        e=m.d(v)
        if e is None: return False
        if e.code in(BIN,CAST,CMP,SEL,EXE,INE,SHU,EXV,INV,UNOP,GEP,58): return all(s.gleich(x) for x in e.werte())
        if e.code==LOAD: return raum(m,e.teile[0][1]) in(1,2) and s.gleich(e.teile[0][1])
        if e.code==CALL: return bool(REIN.match(m.ruf(e)) or LESEN.match(m.ruf(e))) and all(s.gleich(x) for x in m.args(e))
        if e.code==PHI:
            if not all(s.gleich(t[1]) for t in e.teile if t[0]=='s'): return False
            b=s.blk[id(e)];return all(s.zweig_gleich(x) for x in s.zwischen(b))
        return False
    def zwischen(s,b):
        """Bloecke, deren Verzweigung entscheidet, ueber welchen Weg b erreicht wird"""
        i=s.idom(b);M=set();L=list(s.vor[b])
        while L:
            x=L.pop()
            if x in M: continue
            M.add(x)
            if x!=i: L+=s.vor[x]
        return M
    def zweig_gleich(s,b):
        e=s.m.ein[s.B[b][1]]
        if e.code==BR: c=[t[1] for t in e.teile if t[0]=='v'];return not c or s.gleich(c[0])
        return e.code!=SWI
    # ---- obere Schranke ueber die Bits
    def hoechstens(s,v,tief=0):
        m=s.m;w=s.breite(v) or 32;voll=(1<<w)-1;k=m.konst.get(v)
        if k and k[0]==7: return k[1]&voll
        e=m.d(v)
        if e is None or tief>12: return voll
        H=lambda x: s.hoechstens(x,tief+1)
        if e.code==BIN:
            a,b=e.teile[0][1],e.teile[1][1];o=e.teile[2][1]
            if o==10: return min(H(a),H(b))
            if o==0: return min(voll,H(a)+H(b)) if H(a)+H(b)<=voll else voll
            if o in(11,12): return (1<<max(H(a),H(b)).bit_length())-1
            if o==8 and b in m.konst: return H(a)>>(m.konst[b][1]&63)
            if o==7 and b in m.konst: x=H(a)<<(m.konst[b][1]&63);return x if x<=voll else voll
            if o==2: x=H(a)*H(b);return x if x<=voll else voll
        elif e.code==CAST and e.teile[2][1]==1: return H(e.teile[0][1])
        elif e.code==CAST and e.teile[2][1]==0: return min(voll,H(e.teile[0][1]))
        elif e.code==SEL: return max(H(e.teile[0][1]),H(e.teile[1][1]))
        elif e.code==PHI: return max((H(t[1]) for t in e.teile if t[0]=='s'),default=voll)
        elif e.code==CALL:
            r=m.ruf(e);A=m.args(e)
            if r.startswith('air.extract_bits.u.') and A[2] in m.konst: return min(voll,(1<<m.konst[A[2]][1])-1)
            if re.match(r'(llvm\.umin|air\.min\.u)\.',r): return min(H(A[0]),H(A[1]))
            if r.startswith(('air.popcount','llvm.ctpop')): return w
            if 'simd_broadcast_first' in r: return H(A[0])
        return voll
    # ---- Bedingungen, die in Block b sicher gelten
    def tatsachen(s,b):
        R=[];x=b
        while x is not None:
            if len(s.vor[x])==1:
                p=s.vor[x][0];e=s.m.ein[s.B[p][1]]
                if e.code==BR and len(s.nach[p])==2: c=[t[1] for t in e.teile if t[0]=='v'][0];s.zerlege(c,s.nach[p][0]==x,R)
            x=s.idom(x)
        return R
    def zerlege(s,c,wahr,R):
        m=s.m;e=m.d(c)
        if e is None: return
        if e.code==CMP: R.append((e,wahr));return
        if e.code==BIN and s.breite(c)==1:
            a,b=e.teile[0][1],e.teile[1][1];o=e.teile[2][1]
            if o==12 and b in m.konst: return s.zerlege(a,wahr!=bool(m.konst[b][1]&1),R)
            if (o==10 and wahr) or (o==11 and not wahr): s.zerlege(a,wahr,R);s.zerlege(b,wahr,R)
        elif e.code==SEL and s.breite(c)==1:                  # select a,true,b = a oder b ; select a,b,false = a und b
            a,b,k=e.teile[0][1],e.teile[1][1],e.teile[2][1]
            if a in m.konst and m.konst[a][1]&1 and not wahr: s.zerlege(k,False,R);s.zerlege(b,False,R)
            if b in m.konst and not m.konst[b][1]&1 and wahr: s.zerlege(k,True,R);s.zerlege(a,True,R)
def vergl(p,x,y,w):
    S=lambda v: v-(1<<w) if v>>(w-1)&1 else v
    return {32:x==y,33:x!=y,34:x>y,35:x>=y,36:x<y,37:x<=y,38:S(x)>S(y),39:S(x)>=S(y),40:S(x)<S(y),41:S(x)<=S(y)}[p]
GEGEN={34:37,35:36,36:35,37:34,38:41,39:40,40:39,41:38,32:33,33:32};TAUSCH={34:36,35:37,36:34,37:35,38:40,39:41,40:38,41:39,32:32,33:33}
def finde(m,rolle,gepackt=False):
    """Gibt (Aufruf, Wert N, Block von N, obere Schranke) zurueck oder wirft Nein(Grund)."""
    if not m.einfach: raise Nein('mehrere Funktionen')
    s=Sicht(m,rolle);Z=[e for e in m.ein if e.code==CALL and m.ruf(e)=='air.set_primitive_count_mesh'];I=[e for e in m.ein if e.code==CALL and m.ruf(e)=='air.set_index_mesh']
    if len(Z)!=1: raise Nein('%d Aufrufe set_primitive_count'%len(Z))
    k=m.konst.get(m.args(Z[0])[1])
    if not k or k[1]!=SPUREN: raise Nein('Zahl nicht fest 128')
    if s.blk[id(Z[0])]!=0: raise Nein('set_primitive_count nicht am Anfang')
    echt=collections.defaultdict(list)
    for e in I:
        _,platz,wert=m.args(e);p=s.spurwert(platz)
        if p is None or not any(p==[3*i+j for i in range(SPUREN)] for j in range(3)): raise Nein('Dreieck einer anderen Spur')
        w=s.spurwert(wert)
        if w is not None and not any(w): continue            # leeres Dreieck (0,0,0)
        echt[s.blk[id(e)]].append(e)
    if not echt: raise Nein('kein echtes Dreieck')
    gemein=None;alle=[];welle=False
    for b in echt:
        G=[]
        for e,wahr in s.tatsachen(b):
            p=e.teile[2][1];a,c=e.teile[0][1],e.teile[1][1]
            if p not in GEGEN: continue
            if not wahr: p=GEGEN[p]
            for x,y,q in((a,c,p),(c,a,TAUSCH[p])):            # Spurseite x, Zahl y
                L=s.spurwert(x)
                if L is None or s.spurwert(y) is not None: continue
                if not s.gleich(y):
                    d=m.d(y)
                    if not(d is not None and d.code==CALL and m.ruf(d).startswith('air.simd_broadcast_first')): continue
                    if not gepackt: welle=True;continue
                if q==36 and L==list(range(SPUREN)): G.append((y,0))
                elif q==37 and L==list(range(SPUREN)): G.append((y,1))
                elif q in(36,37,40,41): alle.append((q,L[:3]))
        gemein=set(G) if gemein is None else gemein&set(G)
    if not gemein: raise Nein('gepackt' if welle else 'keine Bedingung Spur < N'+(' (andere Form)' if alle else ''))
    gut=[]
    for y,plus in gemein:
        e=m.d(y);b=s.blk[id(e)] if e is not None else 0
        if b in s.pdom[0]: gut.append((s.hoechstens(y)+plus,y,plus,b))
    if not gut: raise Nein('N nicht in einem Block fuer alle Spuren')
    h,y,plus,b=min(gut);return Z[0],y,plus,b,h,s
def setze_zahl(m,ruf,y,plus,b,h,s):
    """verschiebt den Aufruf hinter N und setzt N (bei Bedarf plus 1 und hoechstens 128) ein"""
    e=m.d(y);i32=next(i for i,t in enumerate(m.typen) if t[0]==7 and t[1]==[32]);neu=[]
    assert m.wt[y][1]==i32
    def wert(code,teile,typ): x=Ein(code,teile,None,None,typ);x.wert=len(m.wt);m.wt.append(('ein',typ));m.defs[x.wert]=x;neu.append(x);return x.wert
    K=m.args(ruf)[1]
    if plus: raise Nein('Form Spur <= N: noch nicht gebaut')
    if h>SPUREN: c=wert(CMP,[('t',y),('v',K),('x',36)],m.i1);y=wert(SEL,[('t',y),('v',K),('t',c)],i32)
    m.ein.remove(ruf);j=next(i for i,t in enumerate(ruf.teile) if t[0]=='t');T=list(ruf.teile);assert T[j+2]==('v',K);T[j+2]=('v',y);r=Ein(CALL,T,None,None,None);neu.append(r)
    if e is None: i=0
    else: i=m.ein.index(e)+1
    while i<len(m.ein) and m.ein[i].code==PHI: i+=1
    m.ein[i:i]=neu
def wandle(pfad,gepackt=False):
    """(Bytes, Angaben): neue Datei oder unveraenderte Bytes mit Grund"""
    alt=open(pfad,'rb').read();K,L=ib.lies(pfad)
    if b'"ShaderType":"Mesh"' not in K: return alt,dict(grund='kein Mesh')
    bc=ib.bitcode(L)
    try:
        R,_=rollen(bc);m=Modul(bc);ruf,y,plus,b,h,s=finde(m,R,gepackt);setze_zahl(m,ruf,y,plus,b,h,s)
    except Nein as x: return alt,dict(grund=str(x))
    return ib.setze(K,L,schreibe(m,bc)),dict(grund='',form='einfach' if s.gleich(y) else 'gepackt',block=b,hoechstens=h,bloecke=len(s.B))
if __name__=='__main__':
    for p in sys.argv[1:]:
        n,a=wandle(p);print(Path(p).name[:12],a)
