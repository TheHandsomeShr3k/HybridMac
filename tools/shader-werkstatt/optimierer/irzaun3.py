# SPDX-License-Identifier: GPL-3.0-or-later
"""irzaun3.py: die restlichen Warteaufrufe  air.fence_texture*  (.ir, auf Bit-Ebene).

Was der Aufruf tut (Metal-Sprachbeschreibung, texture.fence()): Er sorgt dafuer, dass ein Faden sein EIGENES frueheres Schreiben in DIESELBE Textur beim naechsten Lesen sieht.
Apples Umsetzer setzt ihn vor jede Lesung aus einer beschreibbaren Textur. zaun.py (Regel 1) hat ihn dort entfernt, wo der Faden vorher gar nichts geschrieben hat.
Seine Regel 2 (anderer Platz) griff nie: platz() suchte eine Division (Nummer 3) statt der Verschiebung (Nummer 8).

Hier dazu:
  Regel 1b  Ein frueheres Schreiben zaehlt nicht, wenn es sich mit der Lesung ausschliesst: der eine Block laeuft nur bei c = wahr, der andere nur bei c = falsch,
            und c wird ausserhalb jeder Schleife berechnet (also je Faden genau einmal).
  Regel 3   Bleiben nur Schreibvorgaenge ueber ANDERE Plaetze uebrig, wird zur Laufzeit gefragt: steht an einem davon dieselbe Textur wie an der gelesenen?
            Nur dann wird gewartet. Bei Pufferbildern zaehlt statt der Kennung, ob sich die Speicherbereiche ueberschneiden.
            Die Frage haengt nur an Festwerten (Plaetze im Deskriptor-Feld), Apple rechnet sie einmal vorab aus.
            GEMESSEN UND VERWORFEN (23.12., bank.aus): schon das Vorhandensein des Aufrufs kostet, nicht das Warten. Mit Laufzeitfrage kein Gewinn (+0,6 bis +2,8 %), ganz ohne Aufruf -11 bis -35 %
            in kurzen Programmen, 0 % in langen. Deshalb Standard regel=2 (ohne Frage).
Bleibt unveraendert: gleicher Platz, unklare Herkunft, Schreiben in GPU-Puffer vor der Lesung eines Pufferbilds."""
import sys,re,collections
from irneed import *
from irlocker import Ein
import bitstrom as bs
SCHREIBT=re.compile(r'air\.(write_(un)?\w*texture|write_texture|atomic\w*texture|imageblock)|air\.\w*atomic\w*_texture')
def _raum(m,v):
    while True:                                                 # Adressrechnungen (GEP) tragen keinen Typ, dort zaehlt der Ausgangszeiger
        x=m.wt[v][1]
        if m.wt[v][0]=='global': return 3                      # Variable auf Programmebene: Gruppenspeicher oder Festwerte, nie GPU-Puffer
        if x is not None and x>=0: return m.typen[x][1][1] if m.typen[x][0]==8 else None
        e=m.defs.get(v)
        if e is not None and e.code==19: return 0              # alloca: nur dieser Faden
        if e is None or e.code!=GEP: return None
        v=next(q[1] for q in e.teile if q[0]!='x')
def _typ(m,art):
    """Nummer eines vorhandenen Typs; art = ('i',64) oder ('p',Ziel,Raum)"""
    for i,t in enumerate(m.typen):
        if art[0]=='i' and t[0]==7 and t[1][0]==art[1]: return i
        if art[0]=='p' and t[0]==8 and list(t[1][:2])==[art[1],art[2]]: return i
    if art[0]=='i' and art[1] not in(8,64): return None        # neuen Typ hinten an die Typtafel haengen (Nummern bleiben)
    B=next(b for b in m.mod.teile if isinstance(b,bs.Block) and b.nr==17);k=next(i for i,x in enumerate(B.teile) if isinstance(x,bs.Satz) and x.code==1)
    B.teile[k]=bs.Satz(3,1,[len(m.typen)+1]);c,o=(7,[art[1]]) if art[0]=='i' else (8,[art[1],art[2]]);B.teile.append(bs.Satz(3,c,o));m.typen.append((c,o));return len(m.typen)-1
def _wer(m,v,merk,t=0):
    """Wertnummer eines reinen Ausdrucks: gleiche Rechnung aus gleichen Festwerten -> gleicher Schluessel"""
    if v in merk: return merk[v]
    if v in m.konst: r=('k',m.konst[v][0],m.konst[v][1] if len(m.konst[v])>1 else None)
    else:
        e=m.d(v);r=('v',v)
        if e is not None and t<60 and (e.code in(BIN,CAST,GEP,SEL,CMP) or e.code==LOAD and _raum(m,e.teile[0][1])==2 and e.teile[-1]==('x',0) or e.code==CALL and m.ruf(e).startswith('llvm.u')):
            r=(e.code,m.ruf(e) if e.code==CALL else None)+tuple(_wer(m,x[1],merk,t+1) if x[0]!='x' else x[1] for x in e.teile if not(e.code==CALL and x[0]=='t'))
            if e.code==CAST and e.teile[2][1]==11: r=_wer(m,e.teile[0][1],merk,t+1)
    merk[v]=r;return r
def _art(n):
    q=re.search(r'texture_(\w+?)(\.|$)',n);return q[1] if q else '?'
def zaun3(m,regel=2):
    """regel: 1 = nur Regel 1b, 2 = dazu "davor nur andere Bildarten geschrieben", 3 = dazu Frage zur Laufzeit (bringt nichts), 9 = alle Aufrufe weg (NUR fuer Zeitversuche)"""
    Z=collections.Counter();F=[e for e in m.ein if e.code==CALL and m.ruf(e).startswith('air.fence_texture')];Z['fence']=len(F)
    if not F: return Z
    if regel==9: weg={id(e) for e in F};m.ein=[e for e in m.ein if id(e) not in weg];Z['alle_weg']=len(F);return Z
    f=Fluss(m);nr={id(e):i for i,e in enumerate(m.ein)}
    def ab(b):
        da=set();st=list(f.nach[b])
        while st:
            x=st.pop()
            if x not in da: da.add(x);st+=f.nach[x]
        return da
    E={}
    def nach(b):
        if b not in E: E[b]=ab(b)
        return E[b]
    S=[]
    for e in m.ein:
        if e.code==CALL and SCHREIBT.search(m.ruf(e)): S.append((e,1))
        elif e.code==STORE and _raum(m,e.teile[0][1]) in(1,None): S.append((e,0))
        elif e.code==CALL and m.ruf(e).startswith('air.atomic.global'): S.append((e,0))
    merk={};weg=set();frage=[]
    def griff(v):
        """Adresse des Deskriptorfelds, aus dem die Textur geladen wird"""
        e=m.d(v)
        while e is not None and e.code==CAST: v=e.teile[0][1];e=m.d(v)
        return e.teile[0][1] if e is not None and e.code==LOAD and e.teile[-1]==('x',0) and _raum(m,e.teile[0][1])==2 else None
    def einmal(c): b=f.ort[c];return b not in nach(b)          # Berechnung liegt in keiner Schleife
    for e in F:
        b=f.blk[id(e)];T=m.args(e)[0];art=_art(m.ruf(e));V=[]
        for s,tex in S:
            a=f.blk[id(s)]
            if not(b in nach(a) or a==b and nr[id(s)]<nr[id(e)]): continue
            if a!=b and any((c,1-w) in f.wache[b] and einmal(c) for c,w in f.wache[a]): Z['ausgeschlossen']+=1;continue
            V.append((s,tex))
        if not V: weg.add(id(e));Z['regel1b']+=1;continue
        if regel<2: Z['bleibt']+=1;continue
        p=griff(T);G={};gut=p is not None
        if gut:
            for s,tex in V:
                if not tex:
                    if 'buffer' in art: gut=False;Z['puffer_vor_pufferbild']+=1;break
                    continue                                    # Schreiben in einen Puffer trifft kein Bild
                x=m.args(s);x=x[0];sa=_art(m.ruf(s))
                if 'atomic' in m.ruf(s): sa=sa or '?'
                if sa!=art and '?' not in(sa,art) and not('buffer' in sa and 'buffer' in art): Z['andere_bildart']+=1;continue
                q=griff(x)
                if q is None: gut=False;Z['griff_unklar']+=1;break
                if _wer(m,q,merk)==_wer(m,p,merk): gut=False;Z['gleicher_platz']+=1;break
                G.setdefault(_wer(m,q,merk),q)
        if not gut: Z['bleibt']+=1;continue
        if not G: weg.add(id(e));Z['regel3_nie']+=1;continue
        def da(v):
            if v in m.konst or m.wt[v][0]!='ein': return True
            o=f.ort[v];return o!=b and f.dom(o,b) or o==b and nr[id(m.d(v))]<nr[id(e)]
        if regel<3: Z['bleibt']+=1;Z['anderer_platz']+=1;continue
        if not all(da(v) for v in [p,*G.values()]): Z['bleibt']+=1;Z['adresse_nicht_da']+=1;continue
        frage.append((e,p,list(G.values()),'buffer' in art))
    if frage:
        i64=_typ(m,('i',64));i8=_typ(m,('i',8));p64=_typ(m,('p',i64,2)) if i64 is not None else None;p8=_typ(m,('p',i8,2)) if i8 is not None else None
        if None in(i64,i8,p64,p8,m.i1): Z['typ_fehlt']+=len(frage);Z['bleibt']+=len(frage);frage=[]
    if frage:
        teilen={};kz={}
        def zahl(n):
            if n not in kz:
                kz[n]=next((v for v,q in m.konst.items() if q[0]==7 and m.wt[v][1]==i64 and q[1]==n),None)
                if kz[n] is None: m.wt.append(('konst',i64));v=len(m.wt)-1;m.konst[v]=(7,n);m.__dict__.setdefault('neukonst',[]).append((v,i64,4,[n<<1]));kz[n]=v
            return kz[n]
        for e,p,G,puffer in frage:
            N=[]
            def neu(code,teile,typ):
                m.wt.append(('ein',typ));x=Ein(code,teile,len(m.wt)-1,None,typ);m.defs[x.wert]=x;N.append(x);return x.wert
            def wort(q,k):                                      # 8 Byte aus dem Deskriptor; q zeigt auf die Kennung (Versatz 8), k = 0 Adresse, 1 Kennung, 2 Angaben
                b_=neu(CAST,[('t',q),('x',p8),('x',11)],p8)
                if k!=1: b_=neu(GEP,[('x',0),('x',i8),('t',b_),('t',zahl_neg(8) if k==0 else zahl(8))],p8)
                return neu(LOAD,[('t',neu(CAST,[('t',b_),('x',p64),('x',11)],p64)),('x',i64),('x',4),('x',0)],i64)
            def zahl_neg(n):
                key=-n
                if key not in kz:
                    kz[key]=next((v for v,q in m.konst.items() if q[0]==7 and m.wt[v][1]==i64 and q[1] in(-n,(1<<64)-n)),None)
                    if kz[key] is None: m.wt.append(('konst',i64));v=len(m.wt)-1;m.konst[v]=(7,-n);m.__dict__.setdefault('neukonst',[]).append((v,i64,4,[n<<1|1]));kz[key]=v
                return kz[key]
            bi=lambda o,a,c,t=None: neu(BIN,[('t',a),('v',c),('x',o)],i64 if t is None else t)
            vg=lambda o,a,c: neu(CMP,[('t',a),('v',c),('x',o)],m.i1)
            c=None
            if puffer: va=wort(p,0);ve=bi(0,va,bi(10,wort(p,2),zahl(0xffffffff)))
            else: vt=wort(p,1)
            for q in G:
                if puffer:
                    wa=wort(q,0);we=bi(0,wa,bi(10,wort(q,2),zahl(0xffffffff)));x=bi(10,vg(36,va,we),vg(36,wa,ve),m.i1)
                else: x=vg(32,wort(q,1),vt)
                c=x if c is None else bi(11,c,x,m.i1)
            teilen[id(e)]=(N,c);Z['regel3_frage']+=1
        # Bloecke teilen:  vorher, Frage, br c -> [fence] -> Rest
        alt=[[] for _ in range(f.N)]
        for e in m.ein: alt[f.blk[id(e)]].append(e)
        folge=[];kopf={};ende={}
        class B:
            def __init__(s): s.ins=[];s.nr=len(folge);folge.append(s)
        def br(*T): x=Ein(BR,list(T),None,None,None);return x
        for i,L in enumerate(alt):
            cur=B();kopf[i]=cur
            for e in L:
                if id(e) in weg: continue
                if id(e) in teilen:
                    N,c=teilen[id(e)];cur.ins+=N;w=B();r=B();cur.ins.append(br(('b',w),('b',r),('v',c)));w.ins+=[e,br(('b',r))];cur=r
                else: cur.ins.append(e)
            ende[i]=cur
        m.ein=[]
        for b in folge:
            for e in b.ins:
                T=e.teile
                if e.code==BR and T[0][0]=='b': e.teile=[('x',t[1].nr) if t[0]=='b' else t for t in T];e.neu=True
                else:
                    if e.code==BR: T=[('x',kopf[t[1]].nr) if t[0]=='x' else t for t in T]
                    elif e.code==SWI: T=[('x',kopf[t[1]].nr) if k>=2 and k%2==0 else t for k,t in enumerate(T)]
                    elif e.code==PHI: T=[('x',ende[t[1]].nr) if t[0]=='x' and k and T[k-1][0]=='s' else t for k,t in enumerate(T)]
                    if T!=e.teile: e.teile=T;e.neu=True
                m.ein.append(e)
        m.bloecke=len(folge)
    else: m.ein=[e for e in m.ein if id(e) not in weg]
    return Z
