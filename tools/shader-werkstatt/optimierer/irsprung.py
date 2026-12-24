# SPDX-License-Identifier: GPL-3.0-or-later
"""irsprung.py: Abschnitte, deren Ergebnisse nur unter EINER Bedingung gebraucht werden, hinter einen echten Sprung legen (.ir, auf Bit-Ebene).

Warum: Die Konsole springt ueber einen Abschnitt, wenn ihn keine Bahn ihrer 64er-Welle braucht. Wo die beiden 32er-Haelften Werte austauschen, laesst unser Uebersetzer diesen Sprung weg,
damit alle Bahnen an den Gruppenschranken ankommen. Seitdem rechnet dort jede Bahn alles mit und wirft es weg. Zwischen zwei Schranken darf aber jede Bahn fuer sich springen.

Was sich aendert: nur, OB gerechnet und gelesen wird, wenn das Ergebnis niemand ansieht. Kein Speichern, kein Schreiben, keine Schranke, kein Befehl ueber mehrere Bahnen wandert.
Verschoben wird nur innerhalb eines Stuecks ohne Speicherwirkung. Lesungen duerfen entfallen, aber nie neu dazukommen.

Verfahren je Block und Stueck (zwischen zwei Befehlen mit Speicherwirkung):
  1. "Bedarf" aus irneed, Lesungen gelten dabei als weglassbar: Menge der Bedingungen, unter denen ein Wert ueberhaupt angesehen wird
  2. die Bedingung (c,w) mit der teuersten Gruppe waehlen; Stueck teilen in  vorher | Gruppe | nachher
  3. vorher; wenn c==w: Gruppe; dann nachher. Ausgaben der Gruppe laufen ueber ein phi, auf dem anderen Weg steht "undef" (es sieht sie niemand an) oder der alte Wert der Auswahl
Mehrere Runden, damit auch verschachtelte Bedingungen drankommen. Danach raeumt irneed (streng) die Auswahlen auf, die der Sprung jetzt garantiert."""
import sys,re,collections,struct
import irneed as n,irbau as ib,bitstrom as bs
from irneed import *
from irlocker import Ein
LES=re.compile(r'air\.(read_(texture|buffer)|sample_(texture|depth)\w*|gather_|sample_compare|get_\w+_texture|get_\w+_texture_buffer|is_null)')
UEBER=re.compile(r'air\.(simd|quad|dfd|fwidth|shuffle|active)|air\.\w*(simd|quad)_')
_streng=n.rein
def liest(m,e): return e.code==LOAD or (e.code==CALL and bool(LES.match(m.ruf(e))))
def frei(m,e): return liest(m,e) or _streng(m,e)
def bahnen(m,e): return e.code==CALL and bool(UEBER.search(m.ruf(e)))
def fluechtig(m,e): return e.code==LOAD and e.teile[-1]==('x',1)
def kosten(m,e):
    if e.code==LOAD: return 6
    if e.code==CALL:
        r=m.ruf(e)
        if LES.match(r): return 4 if 'get_' in r else 24
        if re.search(r'fabs|fmin|fmax|fma\.|saturate|llvm\.|min\.|max\.',r): return 1
        return 4
    if e.code==CAST and e.teile[2][1]==11 or e.code==PHI: return 0
    return 1
class Blk:
    __slots__=('ins','nr','alt','kopf')
    def __init__(b,alt,kopf): b.ins=[];b.nr=None;b.alt=alt;b.kopf=kopf
def undef(m,typ):
    """Konstante 'undef' des Typs; neue kommen ans Ende der Konstanten der Funktion (siehe schreibe3)"""
    t=m.__dict__.setdefault('undefs',{})
    if typ not in t: m.wt.append(('konst',typ));t[typ]=len(m.wt)-1;m.__dict__.setdefault('neukonst',[]).append((t[typ],typ,3,[]))
    return t[typ]
def bitkonst(m,w):
    """Festwert falsch/wahr"""
    for v,q in m.konst.items():
        if q[0]==7 and m.wt[v][1]==m.i1 and (q[1]!=0)==bool(w): return v
    m.wt.append(('konst',m.i1));v=len(m.wt)-1;m.konst[v]=(7,-1 if w else 0);m.__dict__.setdefault('neukonst',[]).append((v,m.i1,4 if w else 2,[3] if w else []));return v
OFFEN=frozenset({'!'})
def braucht(m,f):
    """je Wert die Bedingungen, unter denen er sicher festgelegt ist, also nicht von einem eingesetzten 'undef' abhaengt (fehlt = immer festgelegt, '!' = nicht bestimmbar).
    Nur solche Werte duerfen einen NEUEN Sprung steuern: ein Sprung nach einem unbestimmten Wert waere ein Programmfehler."""
    G=set(m.__dict__.get('undefs',{}).values());Q={};REGEL={}
    if not G: return Q,REGEL
    U=collections.defaultdict(list)
    for e in m.ein:
        if e.wert is not None:
            for v in dict.fromkeys(e.werte()): U[v].append(e)
    leer=frozenset();q=lambda v:OFFEN if v in G else Q.get(v,leer)
    def neu(e):
        T=e.teile
        if e.code==PHI:
            P=[(T[i][1],T[i+1][1]) for i in range(1,len(T)-1,2) if T[i][0]=='s'];b=f.blk[id(e)]
            if not any(q(v) for v,_ in P): return leer
            bb=f.bed[f.idom[b]];r=leer
            for v,p in P:
                if v not in G: r=r|(q(v)-f.kante(p,b));continue
                if not bb or bb[0] not in f.ort or q(bb[0]): return OFFEN        # 'undef' auf diesem Weg: bestimmt, solange der Sprung im Beherrscher den anderen Weg nimmt
                K=f.kante(p,b);x=(bb[0],0) if (bb[0],1) in K else (bb[0],1) if (bb[0],0) in K else None
                if x is None: return OFFEN
                r=r|{x}
            return r if all(x!='!' and f.ort[x[0]]!=b and f.dom(f.ort[x[0]],b) for x in r) else OFFEN
        W=e.werte()
        if e.code==SEL and m.wt[T[2][1]][1]==m.i1:
            a,b,c=(T[k][1] for k in(0,1,2))
            if c in f.ort and not q(c): return (q(a)-f.folge(c,1))|(q(b)-f.folge(c,0))
        if e.code==BIN and e.typ==m.i1 and T[2][1] in(10,11):
            a,b=W[0],W[1];w=int(T[2][1]==10)                     # und: ist b sicher falsch, sobald a unbestimmt ist, bleibt das Ergebnis bestimmt (oder: umgekehrt)
            for a,b in((a,b),(b,a)):
                if q(a) and not q(b) and b in f.ort and q(a)&f.folge(b,w): REGEL[id(e)]=(a,b,w);return q(a)-f.folge(b,w)
            REGEL.pop(id(e),None)
        r=leer
        for v in W: r=r|q(v)
        return r
    st=collections.deque(e for g in G for e in U[g]);drin={id(e) for e in st}
    while st:
        e=st.popleft();drin.discard(id(e));s=neu(e)
        if s!=Q.get(e.wert,leer):
            Q[e.wert]=s
            for u in U[e.wert]:
                if id(u) not in drin: drin.add(id(u));st.append(u)
    return Q,REGEL
def feste(m):
    """Werte, die fuer alle Bahnen gleich sind und die Apples Uebersetzer einmal vorab rechnet: Lesungen aus dem Konstantenspeicher (Schritt konst) und alles, was nur daraus entsteht.
    Die kosten je Bahn nichts. Hinter einem Sprung duerften sie nicht mehr vorab gelesen werden, darum bleiben sie davor."""
    def raum(v):                                                 # Adressraum eines Zeigers; Adressrechnungen (GEP) tragen keinen Typ, dort zaehlt der Ausgangszeiger
        while True:
            x=m.wt[v][1]
            if x is not None and x>=0: return m.typen[x][1][1] if m.typen[x][0]==8 else None
            e=m.defs.get(v)
            if e is None or e.code!=GEP: return None
            v=next(q[1] for q in e.teile if q[0]!='x')
    F=set()
    fest_=lambda v:v in F or v in m.konst or m.wt[v][0] in('konst','fn','global')
    for e in m.ein:                                              # Programmreihenfolge genuegt: phi zaehlt als nicht fest
        if e.wert is None or e.code==PHI: continue
        if e.code==LOAD:
            q=e.teile[0][1]
            if e.teile[-1]==('x',0) and raum(q)==2 and (q in F or m.wt[q][0]=='arg'): F.add(e.wert)
        elif e.code==GEP and all(fest_(t[1]) or m.wt[t[1]][0]=='arg' and raum(t[1])==2 for t in e.teile if t[0]!='x'): F.add(e.wert)
        elif e.code==CAST and m.wt[e.teile[0][1]][0]=='arg' and raum(e.teile[0][1])==2: F.add(e.wert)
        elif _streng(m,e) and e.werte() and all(fest_(v) for v in e.werte()): F.add(e.wert)
    return F
def runde(m,schwelle,Z):
    f=Fluss(m);DS=bedarf(m,f)                                    # streng: jede Lesung zaehlt als Beobachtung ihrer Adresse
    n.rein=frei
    try: D=bedarf(m,f)                                           # frei: eine Lesung, deren Ergebnis niemand ansieht, darf entfallen
    finally: n.rein=_streng
    N=f.N;B=[[] for _ in range(N)];er=set(f.rpo);U=collections.defaultdict(list)
    for e in m.ein:
        B[f.blk[id(e)]].append(e)
        for v in dict.fromkeys(e.werte()): U[v].append(e)
    her=m.__dict__.get('herkunft') or [(i,True) for i in range(N)];unb,regel=braucht(m,f)
    kopf=[Blk(her[i][0],her[i][1]) for i in range(N)];ende=list(kopf);teile_=[[k] for k in kopf];ersatz={};innen=collections.defaultdict(set);zahl=0
    drin=set()                                                   # Werte, die in dieser Runde schon hinter einem Sprung liegen
    sperr=set()                                                  # Werte, von denen die Bedingung eines neuen Sprungs dieser Runde abhaengt: ab jetzt beobachtet
    ahnen={};immer=feste(m)
    def ahn_von(c):
        if c not in ahnen:
            S=set();st=[c]
            while st:
                v=st.pop()
                if v in S: continue
                S.add(v);e=m.defs.get(v)
                if e is not None: st+=e.werte()
            ahnen[c]=S
        return ahnen[c]
    def gut(u,v,x):
        """Benutzung u von v ausserhalb des Abschnitts: ist x dort, wo es darauf ankommt, sicher erfuellt? Lesungen zaehlen streng."""
        k=f.blk[id(u)];T=u.teile
        if u.code==PHI:
            d=DS[u.wert]
            if d is None: return True
            kc=f.ort[x[0]];d=x in d and kc!=k and f.dom(kc,k)
            return all(d or x in f.kante(T[i+1][1],k) for i in range(1,len(T)-1,2) if T[i][0]=='s' and T[i][1]==v)
        if u.wert is not None and _streng(m,u):
            d=DS[u.wert]
            if d is None or x in d or x in f.wache[k]: return True
            if u.code==SEL and T[2][1] in f.ort and m.wt[T[2][1]][1]==m.i1:
                c=T[2][1];return c!=v and (T[0][1]!=v or x in f.folge(c,1)) and (T[1][1]!=v or x in f.folge(c,0))
            return False
        return x in f.wache[k]
    def neu(code,teile,typ=None):
        e=Ein(code,teile,None,None,typ)
        if typ is not None: e.wert=len(m.wt);m.wt.append(('ein',typ));m.defs[e.wert]=e
        return e
    def bleibt(v):
        """Werte, die einen Abschnitt nicht verlassen duerfen (Zeiger, Strukturen, unbekannter Typ)"""
        t=m.wt[v][1];return t is None or t<0 or m.typen[t][0] not in(3,7,10,12)
    def teilen(seg,cur,i,fertig,L):
        """versucht einen Sprung in diesem Stueck; gibt den Block zurueck, in dem es weitergeht"""
        nonlocal zahl
        da={e.wert:e for e in seg if e.wert is not None};W=f.wache[i];K=collections.Counter();C={}
        for e in seg:
            if e.wert is None or e.wert in sperr or e.wert in immer or not frei(m,e) or bahnen(m,e) or fluechtig(m,e): continue
            S=D[e.wert]
            if not S: continue
            S=S-W
            if S:
                C[id(e)]=S;k=kosten(m,e)
                for x in S: K[x]+=k
        best=None
        for x,g in sorted(K.items(),key=lambda q:(-q[1],q[0]))[:8]:
            if g<schwelle or (best and g<=best[0]): break
            c,w=x;kc=f.ort[c]
            vb=sorted(unb.get(c,()),key=str)                     # Voraussetzungen, unter denen c ueberhaupt bestimmt ist: der Sprung prueft sie zuerst
            if vb: Z['bedingung_unbestimmt']+=1;continue               # Bedingung, die nur unter einer Voraussetzung bestimmt ist: kein Sprung (war nur 1 von 100, dafuer die einzige gefundene Fehlerquelle)
            def da_ist(c):
                k=f.ort[c];return (c in da or c in fertig) if k==i else f.dom(k,i)
            if not da_ist(c): continue                           # wird erst spaeter berechnet
            if any(unb.get(q[0]) or not da_ist(q[0]) for q in vb): Z['bedingung_unbestimmt']+=1;continue
            ahn=ahn_von(c)
            for q in vb: ahn=ahn|ahn_von(q[0])
            if not ahn.isdisjoint(drin): Z['naechste_runde']+=1;continue
            G=f.folge(c,w)|W;raus=set()
            for q in vb: G=G|f.folge(*q)
            def aufl(v):
                while v not in ersatz:
                    e=m.d(v)
                    if e is None or e.code!=SEL or m.wt[e.teile[2][1]][1]!=m.i1: return v
                    q=e.teile[2][1]
                    if (q,1) in G: z=e.teile[0][1]
                    elif (q,0) in G: z=e.teile[1][1]
                    else: return v
                    if z in drin: return v
                    v=z
                return v
            while True:
                kl={};T={}
                for e in seg:
                    if e.wert is not None and id(e) in C and x in C[id(e)] and e.wert not in ahn and e.wert not in raus:
                        t=[(q[0],aufl(q[1]))+tuple(q[2:]) if q[0] in('v','t') else q for q in e.teile]
                        if not any(kl.get(q[1])==3 for q in t if q[0]!='x'): kl[e.wert]=2;T[id(e)]=t;continue
                    s=3 if any(kl.get(v) in(2,3) for v in e.werte()) else 1
                    if e.wert is not None: kl[e.wert]=s
                    else: kl[('o',id(e))]=s
                R=[e for e in seg if id(e) in T];ids={id(e) for e in R}
                schlecht={e.wert for e in R if any(id(u) not in ids and (bleibt(e.wert) or not gut(u,e.wert,x) or any(not gut(u,e.wert,q) for q in vb)) for u in U[e.wert])}   # auch jede Voraussetzung muss dort sicher gelten: der Sprung laesst die Gruppe aus, wenn sie fehlt
                if not schlecht: break
                raus|=schlecht
            g=sum(kosten(m,e) for e in R)
            if g<schwelle: continue
            aus=[e for e in R if any(id(u) not in ids for u in U[e.wert])];netto=g-len(aus)
            if netto>=schwelle and (best is None or netto>best[0]): best=(netto,x,kl,T,R,ids,aus,ahn,vb)
        if best is None: cur.ins+=seg;return cur
        netto,(c,w),kl,T,R,ids,aus,ahn,vb=best;m.__dict__.setdefault('vorauss',[]).append((c,w,tuple(vb)));zahl+=1;Z['spruenge']+=1;Z['dahinter']+=len(R);Z['ausgaben']+=len(aus)
        sperr.update(ahn);drin.update(e.wert for e in R);vor=[];nach=[]
        for e in seg:
            if id(e) in ids: e.teile=T[id(e)];e.neu=True
            else: (vor if kl[e.wert if e.wert is not None else ('o',id(e))]==1 else nach).append(e)
        r=Blk(cur.alt,False);b=Blk(cur.alt,False);cur.ins+=vor
        for v in ahn:                                            # UND/ODER, das einen unbestimmten Wert abfaengt, als Auswahl schreiben: die sieht den unbestimmten Wert gar nicht erst an
            u=m.defs.get(v)
            if u is not None and id(u) in regel and u.code==BIN: a_,b_,w_=regel[id(u)];u.code=SEL;u.teile=[('t',a_),('v',bitkonst(m,0)),('t',b_)] if w_ else [('t',bitkonst(m,1)),('v',a_),('t',b_)];u.neu=True;Z['und_als_auswahl']+=1
        cs=c
        for c1,w1 in vb:                                         # Sprung nur, wenn die Voraussetzung gilt UND c==w
            s_=neu(SEL,[('t',cs),('v',bitkonst(m,1-w)),('t',c1)] if w1 else [('t',bitkonst(m,1-w)),('v',cs),('t',c1)],m.i1);cur.ins.append(s_);cs=s_.wert;Z['mit_voraussetzung']+=1
        cur.ins.append(neu(BR,[('x',r),('x',b),('v',cs)] if w else [('x',b),('x',r),('v',cs)]))
        r.ins=R+[neu(BR,[('x',b)])];L+=[r,b];gegen=f.folge(c,1-w);mit=f.folge(c,w)
        for e in aus:
            v=e.wert;typ=m.wt[v][1];fremd=[u for u in U[v] if id(u) not in ids];sel=[]
            for u in fremd:                                  # Auswahl "Bedingung ? neu : alt" direkt durch das phi ersetzen
                if u.code!=SEL or u.wert not in da or kl.get(u.wert)!=3 or u.wert in ersatz: continue
                q=u.teile[2][1];a,z=u.teile[0][1],u.teile[1][1]
                if m.wt[q][1]!=m.i1: continue
                if (q,1) in mit and (q,0) in gegen and a==v and z!=v: alt=z
                elif (q,0) in mit and (q,1) in gegen and z==v and a!=v: alt=a
                else: continue
                if kl.get(alt) in(2,3): continue
                sel.append((u,alt))
            for u,alt in sel:
                p=neu(PHI,[('x',typ),('s',v),('x',r),('s',alt),('x',cur)],typ);b.ins.append(p);ersatz[u.wert]=p.wert;innen[v].add(id(p));Z['auswahl_ersetzt']+=1
            if len(sel)<len(fremd):
                p=neu(PHI,[('x',typ),('s',v),('x',r),('s',undef(m,typ)),('x',cur)],typ);b.ins.append(p);ersatz[v]=p.wert;innen[v].add(id(p))
            innen[v]|=ids
        b.ins+=nach;return b
    for i in range(N):
        if i not in er: kopf[i].ins=B[i]
    for i in f.rpo:                                              # Beherrscher zuerst
        cur=kopf[i];L=B[i];j=0
        while L[j].code==PHI: cur.ins.append(L[j]);j+=1
        seg=[];fertig={e.wert for e in L[:j]}
        for e in L[j:]:
            if e.code in(BR,SWI,RET,UNR) or not(frei(m,e) or bahnen(m,e)) or fluechtig(m,e):
                if seg: cur=teilen(seg,cur,i,fertig,teile_[i]);fertig.update(q.wert for q in seg);seg=[]
                cur.ins.append(e);fertig.add(e.wert)
            else: seg.append(e)
        assert not seg;ende[i]=cur
    if not zahl: return 0
    folge=[b for L in teile_ for b in L]
    for k,b in enumerate(folge): b.nr=k
    def ziel(v,e):
        while v in ersatz and id(e) not in innen[v]: v=ersatz[v]
        return v
    m.ein=[]
    for b in folge:
        for e in b.ins:
            T=[(t[0],ziel(t[1],e))+tuple(t[2:]) if t[0] in('v','t','s') else t for t in e.teile]
            if e.code==BR: T=[('x',(t[1].nr if isinstance(t[1],Blk) else kopf[t[1]].nr)) if t[0]=='x' else t for t in T]
            elif e.code==SWI: T=[('x',kopf[t[1]].nr) if k>=2 and k%2==0 else t for k,t in enumerate(T)]
            elif e.code==PHI: T=[('x',(t[1].nr if isinstance(t[1],Blk) else ende[t[1]].nr)) if t[0]=='x' and k and T[k-1][0]=='s' else t for k,t in enumerate(T)]
            if T!=e.teile: e.teile=T;e.neu=True
            m.ein.append(e)
    m.herkunft=[(b.alt,b.kopf) for b in folge];m.bloecke=len(folge);return zahl
def entruempeln(m):
    lebt=set();st=[];weg={BIN,CAST,SEL,EXE,INE,SHU,CMP,EXV,INV,UNOP,GEP,PHI,FREEZE}
    for e in m.ein:
        if not(e.code in weg or liest(m,e) and not fluechtig(m,e) or e.code==CALL and RUF.match(m.ruf(e))): lebt.add(id(e));st+=e.werte()
    while st:
        e=m.defs.get(st.pop())
        if e is not None and id(e) not in lebt: lebt.add(id(e));st+=e.werte()
    a=len(m.ein);m.ein=[e for e in m.ein if id(e) in lebt];return a-len(m.ein)
def sprung(m,schwelle=32,runden=6,nur_schranken=True):
    Z=collections.Counter()
    if m.i1 is None: return Z
    s=sum(1 for e in m.ein if e.code==CALL and 'barrier' in m.ruf(e));Z['schranken']=s
    if nur_schranken and not s: return Z
    Z['vorher']=len(m.ein)
    for r in range(runden):
        if not runde(m,schwelle,Z): break
        Z['runden']+=1;entruempeln(m)
    if Z['spruenge']: nd=need(m);Z['auswahl_danach_weg']+=nd['weg']
    Z['nachher']=len(m.ein);Z['programme']+=Z['spruenge']>0;return Z
def schreibe3(m,bc):
    """wie irlocker.schreibe, dazu neue Bloecke (Zahl in Satz 1) und neue undef-Konstanten"""
    K=m.__dict__.get('neukonst',[]);bl=m.__dict__.get('bloecke')
    if not K and bl is None: return schreibe(m,bc)
    rahmen=list(m.rahmen);alt=m.rahmen,m.basis,m.wt
    if bl is not None: i=next(i for i,t in enumerate(rahmen) if isinstance(t,bs.Satz) and t.code==1);rahmen[i]=bs.Satz(rahmen[i].abk,1,[bl])
    if K:
        i=next((i for i in range(len(rahmen)-1,-1,-1) if isinstance(rahmen[i],bs.Block) and rahmen[i].nr==11),None)
        if i is None: q=bs.Block(11,4);j=next(i for i,t in enumerate(rahmen) if isinstance(t,bs.Satz) and t.code==1);rahmen.insert(j+1,q)
        else: q=bs.Block(11,rahmen[i].breite);q.abk=rahmen[i].abk;q.teile=list(rahmen[i].teile);rahmen[i]=q
        for v,typ,c,o in K: q.teile+=[bs.Satz(3,1,[typ]),bs.Satz(3,c,list(o))]
    # Nummern: neue Konstanten direkt hinter den alten Werten, danach die Anweisungen
    nr={i:i for i in range(m.basis)};n_=m.basis
    for v,*_ in K: nr[v]=n_;n_+=1
    start=n_
    for e in m.ein:
        if e.wert is not None: nr[e.wert]=n_;n_+=1
    # Umbenennung auf eine Gestalt, die schreibe() versteht: alle Werte auf ihre endgueltige Nummer, basis = start
    ein=m.ein;kopie=[]
    neuwt=[None]*n_
    for v,k in nr.items(): neuwt[k]=m.wt[v]
    ident={}
    for e in ein:
        c=Ein(e.code,[(t[0],nr[t[1]])+tuple(t[2:]) if t[0] not in('x','a') else t for t in e.teile],None if e.wert is None else nr[e.wert],e.satz,e.typ);c.neu=e.neu;kopie.append(c)
        if id(e) in m.alteid: ident[id(c)]=m.alteid[id(e)]
    aid=m.alteid
    try: m.rahmen,m.basis,m.wt,m.ein,m.alteid=rahmen,start,neuwt,kopie,ident;return schreibe(m,bc)
    finally: m.rahmen,m.basis,m.wt=alt;m.ein=ein;m.alteid=aid
