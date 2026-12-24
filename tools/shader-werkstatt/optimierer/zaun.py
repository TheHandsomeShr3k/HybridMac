# SPDX-License-Identifier: GPL-3.0-or-later
"""zaun.py: entfernt unnoetige Aufrufe air.fence_texture* aus den uebersetzten Shadern (.ir). Standard der Bruecke bleibt unberuehrt, es entsteht nur eine neue Cache-Kopie.

Was der Aufruf tut (Metal-Sprachbeschreibung, texture.fence()): Er sorgt dafuer, dass ein Faden sein EIGENES frueheres Schreiben in dieselbe Textur beim naechsten Lesen sieht.
Apples Umsetzer setzt ihn vorsorglich vor JEDE Lesung aus einer beschreibbaren Textur. Fuer andere Faeden ist nicht er zustaendig, sondern die Gruppenschranke (air.wg.barrier).
Regel 1 (streng): Der Aufruf entfaellt, wenn auf keinem Weg vom Programmanfang bis zu ihm irgendein Texturschreiben, eine Texturatomik oder ein Schreiben in
  GPU-Speicher (Puffer, der denselben Speicher zeigen koennte) dieses Fadens liegt. Alle Faeden laufen durch dasselbe Programm: damit ist auch Schreiben -> Schranke -> Lesen abgedeckt.
Regel 2 (je Platz): Er entfaellt auch, wenn davor zwar geschrieben wurde, aber nachweislich nur ueber andere Registerplaetze (anderer fester Platz ab derselben Basis).
Es werden nur Aufrufe geloescht. Rechnungen, Lesungen, Schreiben und Schranken bleiben Bit fuer Bit gleich.

  zaun.py EIN.ir AUS.ir [regel=1|2]"""
import sys,re,collections
from pathlib import Path
import irbau as ib
from irexakt import Modul
from irlocker import schreibe,BR,SWI,RET,CALL,LOAD,GEP,CAST,BIN,STORE
from irkonst import ZEIGER
SCHREIBT=re.compile(r'air\.(write_(un)?\w*texture|write_texture|atomic\w*texture|imageblock)|air\.\w*atomic\w*_texture')
def netz(m):
    """Bloecke und Nachfolger"""
    blk=[];b=0;enden=[]
    for e in m.ein:
        blk.append(b)
        if e.code in(BR,SWI,RET,15): enden.append(e);b+=1
    N=len(enden);nach=[[] for _ in range(N)]
    for i,e in enumerate(enden):
        if e.code==BR: nach[i]=[t[1] for t in e.teile if t[0]=='x'][:2]
        elif e.code==SWI: nach[i]=[t[1] for k,t in enumerate(e.teile) if t[0]=='x' and k>=2 and (k-2)%2==0]
        nach[i]=[j for j in nach[i] if 0<=j<N]
    return blk,nach
def platz(m,v,n=0):
    """Kennung des Heap-Platzes einer Textur: ('fest',Basiswert,Versatz) oder ('wert',Index) oder None"""
    e=m.d(v)
    while e is not None and e.code==CAST and n<8: v=e.teile[0][1];e=m.d(v);n+=1
    if e is None or e.code!=LOAD: return None
    g=m.d(e.teile[0][1])
    while g is not None and g.code==CAST and n<16: g=m.d(g.teile[0][1]);n+=1
    if g is None or g.code!=GEP: return None
    W=[t[1] for t in g.teile if t[0]!='x'];frei=[w for w in W[1:] if w not in m.konst]
    if len(frei)!=1: return ('konst',tuple(m.konst[w][1] for w in W[1:])) if not frei else None
    i=frei[0];d=m.d(i)
    while d is not None and d.code==CAST and n<24: i=d.teile[0][1];d=m.d(i);n+=1
    if d is not None and d.code==CALL and 'umin' in m.ruf(d):
        a=[x for x in m.args(d) if x not in m.konst]
        if len(a)==1:
            s=m.d(a[0])
            if s is not None and s.code==BIN and s.teile[2][1]==3 and s.teile[1][1] in m.konst and m.konst[s.teile[1][1]][1]==5:
                q=s.teile[0][1];p=m.d(q)
                if p is not None and p.code==BIN and p.teile[2][1]==0:
                    x,y=p.teile[0][1],p.teile[1][1]
                    if x in m.konst: x,y=y,x
                    if y in m.konst and m.konst[y][1]%32==0: return ('fest',basis(m,x),m.konst[y][1])
                return ('fest',basis(m,q),0)
    return ('wert',i)
def basis(m,v):
    """gleiche Wurzelkonstante, auch wenn sie mehrmals geladen wird"""
    e=m.d(v)
    if e is not None and e.code==LOAD:
        g=m.d(e.teile[0][1])
        if g is not None and g.code==GEP and all(t[1] in m.konst for t in g.teile[3:] if t[0]!='x'): return ('wurzel',g.teile[2][1],tuple(m.konst[t[1]][1] for t in g.teile[3:] if t[0]!='x'))
        return ('wurzel',e.teile[0][1])
    return ('v',v)
def verschieden(a,b): return a is not None and b is not None and a[0]==b[0]=='fest' and a[1]==b[1] and a[2]!=b[2]
def raeume(m,regel=2):
    Z=collections.Counter();blk,nach=netz(m);N=len(nach);F=[(i,e) for i,e in enumerate(m.ein) if e.code==CALL and m.ruf(e).startswith('air.fence_texture')]
    Z['fence']=len(F)
    if not F: return Z
    def zeigt(v): q=m.typen[m.wt[v][1]] if m.wt[v][1] is not None and m.wt[v][1]>=0 else (0,);return q[0]==ZEIGER and q[1][1]==1
    P0=[(i,e) for i,e in enumerate(m.ein) if (e.code==STORE and zeigt(e.teile[0][1])) or (e.code==CALL and m.ruf(e).startswith('air.atomic.global'))]
    S=[(i,e) for i,e in enumerate(m.ein) if e.code==CALL and SCHREIBT.search(m.ruf(e))]+P0;Z['schreiben']=len(S);Z['pufferschreiben']=len(P0)
    # je Schreiben die danach erreichbaren Bloecke
    def ab(b):
        da=set();st=list(nach[b])
        while st:
            x=st.pop()
            if x not in da: da.add(x);st+=nach[x]
        return da
    E={b:ab(b) for b in {blk[i] for i,_ in S}};weg=set()
    P={i:platz(m,m.args(e)[0]) if e.code==CALL and 'texture' in m.ruf(e) else None for i,e in S}
    for i,e in F:
        p=platz(m,m.args(e)[0]);vor=[j for j,_ in S if blk[i] in E[blk[j]] or (blk[j]==blk[i] and j<i)]
        if not vor: weg.add(id(e));Z['regel1']+=1
        elif regel>=2 and all(verschieden(p,P[j]) for j in vor): weg.add(id(e));Z['regel2']+=1
        else: Z['bleibt']+=1
    m.ein=[e for e in m.ein if id(e) not in weg];return Z
def wandle(q,regel=2):
    if isinstance(q,(bytes,bytearray)): i=q.find(b'MTLB');K,L=q[:i],q[i:]
    else: K,L=ib.lies(q)
    bc=ib.bitcode(L);m=Modul(bc);Z=raeume(m,regel);return (ib.setze(K,L,schreibe(m,bc)) if Z['regel1']+Z['regel2'] else bytes(K)+bytes(L)),Z
if __name__=='__main__':
    b,Z=wandle(Path(sys.argv[1]),int(dict(a.split('=') for a in sys.argv[3:]).get('regel',2)));Path(sys.argv[2]).write_bytes(b);print(Path(sys.argv[1]).name[:16],dict(Z))
