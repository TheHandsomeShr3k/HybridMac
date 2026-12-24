# SPDX-License-Identifier: GPL-3.0-or-later
"""Improves converted shader files with our own optimizers (optimierer/). One file in, one file out, always checked.

For every file: run the chain for its kind -> check the container and its checksum -> let LLVM check the bitcode.
Whatever fails keeps the unchanged original. The untouched originals stay in werkstatt/original.
  full      the newer chain.
  careful   the older chain, for files where the newer one's address rule could matter (optimierer/adrwache.py)."""
import hashlib
import json
import os
import struct
import sys
from pathlib import Path

HIER = Path(__file__).resolve().parent
sys.path.insert(0, str(HIER/'optimierer'))
import adrwache                                                    # noqa: E402
import irbau as ib                                                 # noqa: E402
import kette                                                       # noqa: E402

REZEPTE = json.loads((HIER/'rezepte.json').read_text(encoding='utf-8'))


def optimierer_kennung():
    """Pruefsumme ueber alles, was das Ergebnis bestimmt. Aendert sie sich, wird neu verbessert."""
    h = hashlib.sha256()
    for p in sorted([*(HIER/'optimierer').glob('*.py'), HIER/'rezepte.json', HIER/'verbessern.py']):
        h.update(p.name.encode()+b'\0'+p.read_bytes())
    return h.hexdigest()[:16]


def huelle_ok(b):
    """Container, Laengen und Pruefsumme des Bitcodes."""
    if b[:4] != b'RIMV':
        return 'not a converted shader'
    i = b.find(b'MTLB')
    if i < 0 or struct.unpack('<I', b[12:16])[0] != len(b)-i:
        return 'wrong length'
    bib = b[i:]
    t = ib.teile(bib)
    if t['groesse'] != len(bib):
        return 'wrong library size'
    j = bib.find(b'HASH'+struct.pack('<H', 32))
    if j < 0 or bib[j+6:j+38] != hashlib.sha256(ib.bitcode(bib)).digest():
        return 'wrong checksum'
    return None


def verbessere(q, beweise):
    """Bytes einer .ir-Datei -> (neue Bytes oder None, was geschah). None = Original behalten."""
    art = kette.art_von(q)
    gross = len(q) >= REZEPTE['large_from']
    voll, vorsichtig = (REZEPTE[k].get(art+' large' if gross and art+' large' in REZEPTE[k] else art) for k in ('full', 'careful'))
    if not voll:
        return None, 'kind not handled'
    if huelle_ok(q):
        return None, 'original not readable'
    grund, gelesen, teile = 'no proven step', False, kette.modul(q)
    wege = [('full', voll), ('careful', vorsichtig)]
    try:
        adrwache.pruefe(teile[3])                                  # erspart den meisten fraglichen Dateien den vergeblichen Umbau
    except adrwache.Fraglich:
        del wege[0]
    for name, rezept in wege:
        rezept = kette.rezept_fuer(rezept, beweise)
        for r, zusatz in ((rezept, ''), ('ordnung,'+rezept, ', reordered')) if rezept else ():   # manche Datei ist schon im Original falsch geordnet
            eins, teile = teile, None                              # ein Umbau veraendert sie, der naechste liest neu
            try:
                neu, _ = kette.wandle(q, r, eins)
            except adrwache.Fraglich:
                break                                              # weiter mit dem vorsichtigen Rezept
            except Exception as e:                                 # ein Umbau darf nie die Werkstatt anhalten
                grund, gelesen = '%s: %s' % (type(e).__name__, str(e)[:120]), True
                continue
            if neu == q:
                return None, 'nothing to improve'
            grund, gelesen = huelle_ok(neu) or kette.formal(neu), True
            if not grund:
                return neu, name+zusatz
    return None, ('kept: ' if gelesen else '')+grund.splitlines()[0][:160]


def eine(a):
    """(Name, Ordner Originale, Ordner fertig, Beweise) -> Zeile fuer die Liste. Schreibt das Ergebnis in einem Zug."""
    name, original, ziel, beweise = a
    try:
        q = (Path(original)/name).read_bytes()
        neu, was = verbessere(q, beweise)
        b = q if neu is None else neu
        z = Path(ziel)/name
        if not z.is_file() or z.read_bytes() != b:
            t = z.with_name(name+'.wird.%d' % os.getpid())
            t.write_bytes(b)
            os.replace(t, z)
        return dict(datei=name, art=kette.art_von(q), was=was, alt=len(q), neu=len(b), sha=hashlib.sha256(b).hexdigest())
    except OSError as e:
        return dict(datei=name, was='error: %s' % e.strerror, fehler=True)
    except Exception as e:                                         # unbekannte Bauart: Original bleibt liegen
        return dict(datei=name, was='kept: %s: %s' % (type(e).__name__, str(e)[:120]))


