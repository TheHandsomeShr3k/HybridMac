# SPDX-License-Identifier: GPL-3.0-or-later
"""adrwache.py: darf die Adressregel  schieb  (iradr) auf diese Datei?
Die Regel ist nur fuer gueltige Adressen gleich. Rechnet ein Programm mit einer Nummer, die auch "nichts" (-1) sein kann, landet
der Zugriff mit und ohne Regel an verschiedenen falschen Stellen. Darum gilt eine Datei als fraglich, wenn sie an einer Stelle,
die die Regel umschreiben wuerde,
  schreibt    (Speichern oder Zaehler ueber so eine Adresse), oder
  prueft      (die Adresse haengt an einem Wert, den das Programm irgendwo mit einer negativen Zahl oder seinem Vorzeichen vergleicht).
Ob die Pruefung den Zugriff schuetzt, wird nicht untersucht: im Zweifel fraglich. Fraglich ist kein Fehler im Programm, es
bekommt nur das vorsichtige Rezept."""
from irlocker import BIN, CALL, CAST, CMP, GEP, PHI, SEL, STORE


class Fraglich(Exception):
    """Diese Datei bekommt das vorsichtige Rezept."""


def stellen(m):
    """(GEP, Ausgangswert) jeder Stelle, die iradr.schieben umschreiben wuerde: ((x + K) >> s), geweitet, als Zeigernummer."""
    for e in m.ein:
        if e.code != GEP:
            continue
        for v in e.werte()[1:]:
            d = m.d(v)
            if d is None or d.code != CAST or d.teile[2][1] not in (1, 2):
                continue
            b = m.d(d.teile[0][1])
            if b is None or b.code != BIN or b.typ not in m.i32 or b.teile[2][1] != 8 or b.teile[1][1] not in m.konst:
                continue
            s, a = m.konst[b.teile[1][1]][1], m.d(b.teile[0][1])
            if not 1 <= s <= 4 or a is None or a.code != BIN or a.teile[2][1] != 0 or a.teile[1][1] not in m.konst:
                continue
            k = m.konst[a.teile[1][1]][1]
            if 0 < k < 1 << 28 and not k & ((1 << s)-1):
                yield e, a.teile[0][1]


def geprueft(m):
    """Werte, die irgendwo mit einer negativen Zahl oder auf ihr Vorzeichen verglichen werden."""
    g, gedreht = set(), {38: 40, 39: 41, 40: 38, 41: 39}
    for e in m.ein:
        if e.code != CMP or e.teile[2][1] < 32:
            continue
        a, b, p = e.teile[0][1], e.teile[1][1], e.teile[2][1]
        for x, y, art in ((a, b, p), (b, a, gedreht.get(p, p))):
            k = m.konst.get(y)
            if k is not None and k[0] == 7 and (k[1] < 0 or (k[1] == 0 and art in (39, 40))):
                g.add(x)
    return g


def pruefe(m):
    """wirft Fraglich, wenn die Regel hier nicht angewendet werden soll"""
    st = list(stellen(m))
    if not st:
        return
    zeiger = {e.wert for e, _ in st}
    for e in m.ein:                                      # Zeiger, die von so einer Adresse abgeleitet sind (Anweisungen stehen in Reihenfolge)
        if e.wert is not None and e.code in (GEP, CAST, SEL, PHI) and any(v in zeiger for v in e.werte()):
            zeiger.add(e.wert)
    for e in m.ein:
        if e.code == STORE and e.teile[0][1] in zeiger:
            raise Fraglich('writes')
        if e.code == CALL and any(v in zeiger for v in e.werte()) and 'load' not in (m.ruf(e) or ''):
            raise Fraglich('writes')
    g = geprueft(m)
    if not g:
        return
    gesehen, offen = set(), [x for _, x in st]
    while offen:
        v = offen.pop()
        if v in gesehen or v in m.konst:
            continue
        gesehen.add(v)
        if v in g:
            raise Fraglich('tests')
        d = m.d(v)
        if d is not None and (d.code in (BIN, CAST, SEL, PHI) or d.code == CALL and
                              any(k in (m.ruf(d) or '') for k in ('broadcast', 'shuffle', 'min', 'max', 'clamp'))):
            offen.extend(d.werte())
