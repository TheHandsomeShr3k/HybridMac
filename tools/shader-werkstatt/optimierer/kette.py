# SPDX-License-Identifier: GPL-3.0-or-later
"""kette.py: die Umbauschritte fuer eine Shaderdatei hintereinander, im Speicher. Reine Rechnung auf dem Bitcode, der auf
diesem Mac aus der eigenen Spielkopie entstanden ist; hier steht kein Shader und keine Kennung eines Shaders.

Rezept = Text wie "entkette,exakt4=2,need,konst=64" ; Reihenfolge wie angegeben, +WORT = Zusatz, =ZAHL = Wert.
  entkette   verschachtelte Minimum-Ketten der Uebersetzung aufloesen (irentkette)
  exakt4     Schutzformen der Uebersetzung durch gleichwertige kuerzere ersetzen (irexakt4), +fminform = zweite Schreibweise, Zahl = Durchgaenge
  exakt      dasselbe, aeltere und vorsichtigere Fassung (irexakt3)
  need       nie gelesene alte Werte weglassen (irneed)
  zaun=1     Compute: Warteaufrufe vor Lesungen beschreibbarer Bilder weg, wenn der Faden vorher nie in ein Bild schreibt (zaun)
  zaun3=2    Compute: dasselbe je Weg durch das Programm, nur wo beweisbar nichts zu warten ist (irzaun3)
  zahl=2     Mesh: genaue Dreieckszahl statt 128 (irzahl)
  ordnung    Berechnung vor die erste Benutzung ziehen, fuer Dateien, die schon im Original falsch geordnet sind (irordnung)
  sprung=32  Compute: Abschnitte, die nur unter einer Bedingung gebraucht werden, hinter einen echten Sprung (irsprung)
  konst=64   Festwerte vorab lesen (irkonst2), Zahl der Worte
  marke      Compute: eine Lesung so kennzeichnen, dass Apples Uebersetzer in grossen Programmen weniger auslagert (irmarke)
  adr+schieb=sext   Adressen so rechnen, dass Nachbarwerte zusammen gelesen werden (iradr). Nur fuer gueltige Adressen gleich, darum davor adrwache
  teile      streng gerundetes 1/x als schnelle Naeherung mit einer Nachbesserung (irknapp). Gilt nur, wo beweis/ es auf DIESER Grafikkarte gezeigt hat
  knapp+null+eins=nan   kurze Formen fuer Nicht-Zahlen und winzige Zahlen (irknapp). Gilt ebenso nur mit bestandenem Beweis"""
import collections
import subprocess as sp
import sys
from pathlib import Path

if str(Path(__file__).resolve().parent) not in sys.path:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.setrecursionlimit(20000)
import adrwache                   # noqa: E402
import iradr                      # noqa: E402
import irbau as ib                # noqa: E402
import irentkette                 # noqa: E402
import irexakt3 as x3             # noqa: E402
import irexakt4 as x4             # noqa: E402
import irknapp                    # noqa: E402
import irkonst2                   # noqa: E402
import irmarke                    # noqa: E402
import irneed                     # noqa: E402
import irordnung                  # noqa: E402
import irsprung                   # noqa: E402
import irzahl                     # noqa: E402
import irzaun3                    # noqa: E402
import zaun as irzaun             # noqa: E402

COMPUTE = ('Compute', 'Kernel')
# Diese Schritte stuetzen sich darauf, wie die Grafikkarte mit Nullen, winzigen Zahlen und Nicht-Zahlen rechnet. Sie laufen
# nur, wenn beweis/ genau das auf der eigenen Grafikkarte gezeigt hat (Name des Beweises rechts).
BEWEIS = {'entkette': 'zeros', 'exakt': 'zeros', 'exakt4': 'zeros', 'knapp': 'short', 'teile': 'reciprocal'}


def exakt(m, w, zus):
    m.fminform = 'fminform' in zus
    return x3.Umbau(m).los(False, False)


def exakt4(m, w, zus):
    m.fminform = 'fminform' in zus
    s = collections.Counter()
    for i in range(int(w or 1)):
        u = x4.Umbau(m)
        z = u.los(False, False)
        z['P'] = len(u.P)
        s.update({('n%d_' % (i+1) if i else '')+a: b for a, b in z.items()})
        if not i and not (z['nullzeichen_weg'] or z['nan_nie']):
            break
    return s


def adresse(m, w, zus):
    if 'schieb' in zus:
        adrwache.pruefe(m)        # wirft adrwache.Fraglich
    return iradr.ohneueberlauf(m, tuple([w or 'sext']+zus))


def zahl(m, w, zus):
    if m.art != 'Mesh':
        return {}
    try:
        ruf, y, plus, b, h, s = irzahl.finde(m, m.rollen(), int(w or 1) > 1)
        irzahl.setze_zahl(m, ruf, y, plus, b, h, s)
    except irzahl.Nein:
        return {'bleibt': 1}
    return {'genau': 1, 'mit_deckel': int(h > irzahl.SPUREN)}


SCHRITTE = {
    'entkette': lambda m, w, zus: irentkette.entkette(m),
    'exakt4': exakt4,
    'exakt': exakt,
    'need': lambda m, w, zus: irneed.need(m),
    'zaun': lambda m, w, zus: irzaun.raeume(m, int(w or 1)) if m.art in COMPUTE else {},
    'zaun3': lambda m, w, zus: irzaun3.zaun3(m, int(w or 2)),
    'zahl': zahl,
    'ordnung': lambda m, w, zus: irordnung.ordnung(m),
    'sprung': lambda m, w, zus: irsprung.sprung(m, int(w or 32), nur_schranken='alle' not in zus) if m.art in COMPUTE else {},
    'konst': lambda m, w, zus: irkonst2.umstellen(m, budget=int(w or 64)),
    'marke': lambda m, w, zus: irmarke.marke(m) if m.art in COMPUTE else {},
    'adr': adresse,
    'teile': lambda m, w, zus: irknapp.teile(m, int(w or 80)),
    'knapp': lambda m, w, zus: irknapp.knapp(m, tuple([w or 'nan']+zus)),
}


def art_von(kopf):
    """Compute | Fragment | Mesh | Vertex | ... aus der Beschreibung am Anfang einer .ir-Datei."""
    i = kopf.find(b'"ShaderType":"')
    a = kopf[i+14:i+34].split(b'"')[0].decode() if i >= 0 else '?'
    return 'Compute' if a == 'Kernel' else a


def modul(q):
    kopf, bib = (q[:q.find(b'MTLB')], q[q.find(b'MTLB'):]) if isinstance(q, (bytes, bytearray)) else ib.lies(q)
    bc = ib.bitcode(bib)
    m = x3.Modul(bc)
    i = kopf.find(b'"ShaderType":"')
    m.art = kopf[i+14:i+34].split(b'"')[0].decode() if i >= 0 else '?'
    m.rollen = lambda: irzahl.rollen(bc)[0]
    return kopf, bib, bc, m


def wandle(q, rezept, teile=None):
    """Datei oder Bytes -> (neue Bytes, Zaehler je Schritt). `teile` = schon gelesenes Ergebnis von modul(q)."""
    kopf, bib, bc, m = teile or modul(q)
    zaehler = collections.Counter()
    for s in rezept.split(','):
        n, _, w = s.partition('=')
        n, *zus = n.split('+')
        zaehler.update({n+'_'+k: v for k, v in SCHRITTE[n](m, w, zus).items() if isinstance(v, (int, float))})
    return ib.setze(kopf, bib, irsprung.schreibe3(m, bc)), zaehler


def formal(b):
    """None = LLVM liest den Bitcode und nimmt ihn an: jeder Wert ist berechnet, bevor er benutzt wird, Typen und Vorgaenger stimmen."""
    bc = ib.bitcode(b[b.find(b'MTLB'):])
    t = sp.run([ib.llvm()+'llvm-dis', '-o', '-', '-'], input=bc, capture_output=True)
    if t.returncode:
        return 'llvm-dis: '+t.stderr.decode('utf-8', 'replace')[:300]
    r = sp.run([ib.llvm()+'llvm-as', '-o', '/dev/null', '-'], input=t.stdout, capture_output=True)
    return 'llvm-as: '+r.stderr.decode('utf-8', 'replace')[:300] if r.returncode else None


def rezept_fuer(rezept, bewiesen=()):
    """Das Rezept ohne die Schritte, deren Beweis auf dieser Grafikkarte fehlt."""
    name = lambda s: s.partition('=')[0].split('+')[0]
    return ','.join(s for s in rezept.split(',') if BEWEIS.get(name(s)) in (None, *bewiesen))
