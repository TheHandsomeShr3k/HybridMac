# SPDX-License-Identifier: GPL-3.0-or-later
"""irordnung.py: behebt einen Fehler unserer Uebersetzung (RC_3, schon im Originalcache): In einzelnen Mesh-Shadern steht die Umrechnung eines Werts (halbe -> ganze Genauigkeit)
im selben Block HINTER ihrer ersten Benutzung. Der Wert ist dort noch nicht berechnet. Die Berechnung wird vor die erste Benutzung gezogen, samt allem, was sie braucht.
Nur innerhalb eines Blocks, nur wirkungsfreie Befehle; sonst bleibt der Shader, wie er ist (ValueError)."""
import sys
from irneed import rein,UNR
from irlocker import BR,SWI,RET,PHI
def ordnung(m):
    neu=[];block=[];Z={'vorgezogen':0}
    def fertig():
        stelle={e.wert:i for i,e in enumerate(block) if e.wert is not None};da=set();raus=[]
        def lege(e,tiefe=0):
            if id(e) in da: return
            if tiefe>400: raise ValueError('ordnung: Kette zu lang')
            da.add(id(e))
            if e.code!=PHI:
                for v in e.werte():
                    i=stelle.get(v)
                    if i is None or id(block[i]) in da: continue
                    q=block[i]
                    if i>stelle_e(e):
                        if q.code==PHI or not rein(m,q): raise ValueError('ordnung: laesst sich nicht vorziehen')
                        Z['vorgezogen']+=1
                    lege(q,tiefe+1)
            raus.append(e)
        ort={id(e):i for i,e in enumerate(block)}
        def stelle_e(e): return ort[id(e)]
        for e in block: lege(e)
        neu.extend(raus)
    for e in m.ein:
        block.append(e)
        if e.code in(BR,SWI,RET,UNR): fertig();block=[]
    assert not block and len(neu)==len(m.ein)
    if Z['vorgezogen']: m.ein[:]=neu
    return Z
