# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""A guard for every ray in the replacement programs for ray tracing, put in on this Mac before they are compiled.

The published programs leave a ray out when it is not a number. Many of them let one with an endless or huge origin or direction
through, and nothing we know of promises that a graphics chip is done with such a ray at once: it could meet nearly every box of the
scene. This is a precaution. No hang was traced back to such a ray so far.

This makes a copy of the checked source in which each TraceRayInline takes its ray through one small function. A ray that can
be used stays as it is, bit for bit. Any other becomes a ray that ends at the first box and hits nothing."""
import re
import shutil
from pathlib import Path

from ersatz import Fehler

KOPF = 'view_heap_layout.hlsli'                                      # die gemeinsame Kopfdatei; ersatz.py haengt seine Hilfen auch dort an
NAME = 'winmac_guarded_ray'
# Verglichen werden die Bits, nicht die Kommazahlen: Mit schneller Gleitkommarechnung darf ein Uebersetzer annehmen, dass nie NaN oder Unendlich vorkommt, und
# Vergleiche von Kommazahlen danach umstellen. Eine Summe von Quadraten ist nie negativ, und dann ordnen die Bits wie die Zahlen: Unendlich und NaN liegen ganz oben.
SCHUTZ = '''
RayDesc %s(RayDesc ray)
{
    uint origin = asuint(dot(ray.Origin, ray.Origin));
    uint direction = asuint(dot(ray.Direction, ray.Direction));
    if (origin >= asuint(1.0e14f) || direction == 0u || direction >= asuint(1.0e12f))
    {
        ray.Origin = float3(5.0e6f, 5.0e6f, 5.0e6f);
        ray.Direction = float3(1.0f, 1.0f, 1.0f);
        ray.TMin = 0.0f;
        ray.TMax = 1.0e-3f;
    }
    return ray;
}
''' % NAME
RUF = re.compile(r'\bTraceRayInline\b')
KOMMENTAR = re.compile(r'"[^"\n]*"|//[^\n]*|/\*.*?\*/', re.S)
BINDET_EIN = re.compile(r'(?m)^[ \t]*#[ \t]*include[ \t]+"(?:[^"\n]*/)?%s"' % re.escape(KOPF))


def ohne_kommentare(t):
    """Derselbe Text, gleich lang, mit Leerzeichen statt der Kommentare"""
    return KOMMENTAR.sub(lambda m: m[0] if m[0][0] == '"' else re.sub(r'[^\n]', ' ', m[0]), t)


def strahl(t, auf):
    """(Anfang, Ende) des vierten und letzten Werts in der Klammer, die bei `auf` beginnt, sonst None"""
    tiefe, kommas = 0, []
    for i in range(auf, len(t)):
        if t[i] in '([{':
            tiefe += 1
        elif t[i] in ')]}':
            tiefe -= 1
            if not tiefe:
                return (kommas[2]+1, i) if len(kommas) == 3 and t[kommas[2]+1:i].strip() else None
        elif t[i] == ',' and tiefe == 1:
            kommas.append(i)
    return None


def abgesichert(t):
    """(der Text mit dem Schutz um jeden Strahl, wie viele es sind). Was nicht aussieht wie erwartet, ist ein Fehler: Keiner darf ungeschuetzt bleiben"""
    nackt, aus, ab, n = ohne_kommentare(t), [], 0, 0
    for m in RUF.finditer(nackt):
        wo = strahl(nackt, m.end()) if nackt[m.start()-1:m.start()] == '.' and nackt[m.end():m.end()+1] == '(' else None
        if not wo:
            raise Fehler('A ray query in the source does not look as expected. The ray tracing programs are not built.')
        wort = nackt[wo[0]:wo[1]].strip()
        anfang = nackt.index(wort, wo[0])
        aus += [t[ab:anfang], NAME, '(', wort, ')']
        ab, n = anfang+len(wort), n+1
    if n and not BINDET_EIN.search(nackt):
        raise Fehler('A program with ray queries does not include %s. The ray tracing programs are not built.' % KOPF)
    return ''.join(aus)+t[ab:], n


def absichern(quelle, ziel):
    """Kopie des ganzen Ordners quelle nach ziel, mit dem Schutz. Rueckgabe: {Datei: Zahl der Strahlen} fuer jede, die welche hat"""
    ziel, je = Path(ziel), {}
    shutil.copytree(quelle, ziel)
    for p in sorted(ziel.rglob('*.hlsl*')):
        t = p.read_text(encoding='utf-8')
        if p.name == KOPF:
            kopf, schluss, rest = t.rpartition('#endif')
            if not schluss:
                raise Fehler('%s does not look as expected. The ray tracing programs are not built.' % KOPF)
            t = kopf+SCHUTZ+schluss+rest
        t, n = abgesichert(t)
        p.write_text(t, encoding='utf-8')
        if n:
            je[p.relative_to(ziel).as_posix()] = n
    da = sum(len(RUF.findall(ohne_kommentare(p.read_text(encoding='utf-8')))) for p in Path(quelle).rglob('*.hlsl*'))
    if not da or sum(je.values()) != da:
        raise Fehler('Only %d of %d ray queries got their guard. The ray tracing programs are not built.' % (sum(je.values()), da))
    return je
