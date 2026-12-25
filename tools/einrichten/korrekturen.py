#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Fixes for single programs of the game: the data file our program reads with WINMAC_CODE_FIXES (its form is described in
crates/winmac-shader/src/emit/corrections.rs).

The fixes are not ours, and they name programs of the game. So this repository contains none of them: The author of the original
WinMac publishes them in one file of its source (GPL-3.0-or-later). Setup asks, gets that one file, checks its checksum and
writes the data file from it, on this Mac and only here. This program knows how to read both, and nothing that is in them.

  korrekturen.py make SOURCE TARGET     SOURCE: that file of the original, TARGET: the data file
  korrekturen.py check FILE             is a data file in order, and how many programs does it name?"""
import hashlib
import os
import re
import sys
from pathlib import Path

ORDNER, DATEI = 'korrekturen', 'korrekturen.txt'                     # im Ordner nur-lokal, neben ersatz
# Die Datei des Originals, und was daraus wird. Beides ist fest: Eine andere Datei oder ein anderes Ergebnis wird nie benutzt.
MARKE, PFAD, BYTE = 'v0.1.15', 'crates/winmac-shader/src/emit/water.rs', 15667
SUMME = '8bc5fce89186587055aec3b2dfe26226fe3401fd2f5a674e52f619bd2847c44b'
ERGEBNIS = 'fb8105bbe1847df5e912742177c5ca8502d841e672eff488a5fdb1e8fb2490e5'
KOPF = 'WinMac program corrections 1'
GROSS, LANG = 4 << 20, 16 << 20                                       # dieselben Grenzen wie im Programm
RAND = ''.join(c for c in map(chr, range(0x3001)) if c.isspace() and c not in '\x1c\x1d\x1e\x1f')      # was es am Ende einer Zeile uebergeht; Python hielte auch diese vier dafuer


class Fehler(Exception):
    """Ein Grund in einem Satz, der so angezeigt werden kann."""


def fnv(b):
    """FNV-1a, 64 Bit"""
    h = 0xcbf29ce484222325
    for x in b:
        h = (h ^ x)*0x100000001b3 % 2**64
    return h


# ---- Die Datendatei lesen ---------------------------------------------------------------------------------------------------
class Zahlen:
    """Die Zahlen eines Eintrags der Reihe nach, geprueft wie im Programm"""

    def __init__(self, worte):
        self.worte = worte

    def naechste(self, stellen, genau=False):
        if not self.worte:
            raise Fehler('a number is missing')
        w = self.worte.pop(0)
        if not re.fullmatch('[0-9a-f]{%d}' % stellen if genau else '[0-9a-f]{1,%d}' % stellen, w):
            raise Fehler("'%s' is no hexadecimal number of %s%d digits" % (w[:40], '' if genau else 'up to ', stellen))
        return int(w, 16)

    def stelle(self, hoechstens):
        n = self.naechste(8)
        if n % 4 or n > hoechstens:
            raise Fehler('%x is no multiple of 4 up to %x' % (n, hoechstens))
        return n


def lesen(text):
    """{Kennung des Programms: seine Eintraege in einer festen Form}. Prueft jede Angabe wie das Programm selbst
    (Corrections::parse): Passt eine nicht, gilt die ganze Datei nicht. Gleiche Form = gleiche uebersetzte Fassung."""
    da, dieses, ganz, bisher = {}, None, False, 0
    for n, zeile in enumerate(re.findall(r'[^\n]*\n|[^\n]+', text), 1):
        try:
            if ganz:
                raise Fehler("something follows the last line's sum")
            davor, bisher = text[:bisher], bisher+len(zeile)
            zeile = zeile.rstrip(RAND)
            if n == 1:
                if zeile != KOPF:
                    raise Fehler("it does not begin with '%s'" % KOPF)
                continue
            if not zeile or zeile.startswith('#'):
                continue
            was, *worte = re.split(r'[ \t\f\r]+', zeile.strip(' \t\f\r'))
            z = Zahlen(worte)
            if was == 'program':
                k = '%016x' % z.naechste(16, True)
                dieses = dict(laenge=z.stelle(LANG), summe=z.naechste(16, True), stuecke=[], pruefung=None)
                if not dieses['laenge']:
                    raise Fehler('a program without code')
                if k in da:
                    raise Fehler('a program a second time')
                da[k] = dieses
            elif was in ('replace', 'check') and dieses is None:
                raise Fehler('an entry before the first program')
            elif was == 'replace':
                von, bis = z.stelle(dieses['laenge']), z.stelle(dieses['laenge'])
                w = [z.naechste(8) for _ in range(len(z.worte))]
                if von >= bis:
                    raise Fehler('the stretch %x to %x has no length' % (von, bis))
                if len(w) > (bis-von)//4:
                    raise Fehler('%d words do not fit into %x to %x' % (len(w), von, bis))
                dieses['stuecke'].append((von, bis, w))
            elif was == 'check':
                orte = [(z.naechste(2), z.naechste(6)) for _ in range(2)]
                bit = z.naechste(2)
                lesungen = [z.stelle(max(0, dieses['laenge']-8)) for _ in range(len(z.worte))]
                if any(o[1] % 8 for o in orte) or orte[0] == orte[1] or bit > 31:
                    raise Fehler('the places of the image and its record, or the bit, cannot be right')
                if not lesungen or len(set(lesungen)) < len(lesungen) or dieses['pruefung']:
                    raise Fehler('a check needs loads, each once, and a program has one check')
                dieses['pruefung'] = (*orte[0], *orte[1], bit, *sorted(lesungen))
            elif was == 'sum':
                if z.naechste(16, True) != fnv(davor.encode()):
                    raise Fehler('the sum is not that of the lines above: the file is cut or was changed')
                ganz = True
            else:
                raise Fehler("'%s' is no entry" % was[:40])
            if z.worte:
                raise Fehler("'%s' is one word too many" % z.worte[0][:40])
        except Fehler as e:
            raise Fehler('line %d: %s' % (n, e)) from None
    if not ganz:
        raise Fehler('its last line, the sum, is missing: the file is cut')
    for k, p in da.items():
        p['stuecke'].sort()
        if any(a[1] > b[0] for a, b in zip(p['stuecke'], p['stuecke'][1:])):
            raise Fehler('program %s: two stretches overlap' % k)
        if any(at+8 > von and at < bis for at in (p['pruefung'] or ())[5:] for von, bis, _ in p['stuecke']):
            raise Fehler('program %s: a load lies in a stretch' % k)
        if not p['stuecke'] and not p['pruefung']:
            raise Fehler('program %s: it has no entry' % k)
    if not da:
        raise Fehler('it names no program')
    return {k: form(p) for k, p in da.items()}


def eintraege(stuecke, pruefung):
    """Die Zeilen zu einem Programm"""
    return [' '.join([was, *('%x' % x for x in zahlen)]) for was, zahlen in [('replace', (von, bis, *w)) for von, bis, w in stuecke]+[('check', pruefung)]*bool(pruefung)]


def form(p):
    """Die Eintraege eines Programms in ihrer einen Form, wie Correction::key_text"""
    return '\n'.join([KOPF, '%x %016x' % (p['laenge'], p['summe']), *eintraege(p['stuecke'], p['pruefung'])])+'\n'


def schreiben(programme, *bemerkungen):
    """Der Text einer Datendatei. programme: [(Kennung, Laenge, Summe, [(von, bis, Worte)], Pruefung oder None)]"""
    t = '\n'.join([KOPF, *('# '+b for b in bemerkungen)]+[z for k, laenge, summe, *rest in programme for z in ('program %s %x %016x' % (k, laenge, summe), *eintraege(*rest))])+'\n'
    return t+'sum %016x\n' % fnv(t.encode())


def datei_lesen(p):
    """Wie lesen(), aus einer Datei. Fehlt sie oder taugt sie nicht, ist das ein Fehler mit einem Grund."""
    try:
        if Path(p).stat().st_size > GROSS:
            raise Fehler('it is too large')
        return lesen(Path(p).read_bytes().decode('utf-8'))
    except OSError as e:
        raise Fehler('it cannot be read (%s)' % (e.strerror or e)) from None
    except UnicodeDecodeError:
        raise Fehler('it is no text') from None


# ---- Aus dem Quelltext des Originals ----------------------------------------------------------------------------------------
# Rust, aber nur Konstanten: Listen von Zahlen. Welche Konstante was ist, sagt ihr Typ, nicht ihr Name. Fuer wen ein Eintrag gilt, steht dort in den
# Kommentaren: die ersten 16 Ziffern vom Hash des Programms. Darum bleiben von jedem Kommentar genau solche Kennungen uebrig, als "#Kennung".
KENNUNG = re.compile(r'(?<!\w)[0-9a-f]{16}(?!\w)')
KONSTANTE = re.compile(r'(?m)^(?:pub(?:\(\w+\))?\s+)?const\s+(\w+)\s*:\s*([^=]+?)\s*=\s*([^;]*);')
STUECK = re.compile(r'#(\w+)|\bCode\s*\{\s*len:([^,]+),\s*fnv:([^,]+),\s*from:([^,]+),\s*to:([^,]+),\s*words:\s*&\[([^\]]*)\],?\s*\}')


def umwandeln(text):
    """Der Text der Datendatei aus dem Quelltext des Originals"""
    text = re.sub(r'//[^\n]*', lambda m: ' '.join('#'+k for k in KENNUNG.findall(m[0])), text.split('\n#[cfg(test)]')[0])
    arten, namen, davor = {}, {}, 0
    for m in KONSTANTE.finditer(text):
        name, typ, wert = m.groups()
        arten.setdefault(re.sub(r'\s+|(?<=str);.*(?=\])', '', typ), []).append((wert, re.findall(r'#(\w+)', text[davor:m.start()])))
        davor = m.end()
        if typ == 'u32':
            namen[name] = wert

    def zahl(t):
        t = t.strip()
        t = namen.get(t, t).strip().replace('_', '')
        if not re.fullmatch(r'(?:0x[0-9a-fA-F]+|\d+)(?:\s*(?:\*|<<)\s*\d+)?', t):
            raise Fehler("'%s' is not a number this program reads" % t[:40])
        a, was, b = re.fullmatch(r'(\w+)(?:\s*(\*|<<)\s*(\d+))?', t).groups()
        a = int(a, 16 if a.startswith('0x') else 10)
        return a if not was else a*int(b) if was == '*' else a << int(b)

    def zahlen(t):
        return [zahl(x) for x in t.strip().strip('()&[]').split(',') if x.strip()]

    def nur(typ, anzahl=1):
        x = arten.get(typ, [])
        if len(x) != anzahl:
            raise Fehler('%d constants of the type %s, not %d' % (len(x), typ, anzahl))
        return x
    # Die Stuecke: Eine Kennung steht im Kommentar vor dem ersten Stueck eines Programms, die folgenden haben dieselbe Laenge und Summe
    wem, stuecke, kennung = {}, [], None
    (liste, _), = nur('&[Code]')
    for m in STUECK.finditer(liste):
        if m[1]:
            if kennung:
                raise Fehler('two programs are named before one entry')
            kennung = m[1]
            continue
        code = zahl(m[2]), zahl(m[3])
        if kennung and wem.setdefault(code, kennung) != kennung:
            raise Fehler('one code is named as two programs')
        kennung = None
        stuecke.append((code, zahl(m[4]), zahl(m[5]), zahlen(m[6])))
    if kennung or len(stuecke) != liste.count('Code'):
        raise Fehler('an entry has another form than expected')
    # Die Pruefung: ein Programm, seine Lesungen, wo sein Bild und wo dessen Vermerk liegt, und das Bit darin
    (code, hier), = nur('(usize,u64)')
    code = tuple(zahlen(code))
    if len(hier) != 1 or wem.setdefault(code, hier[0]) != hier[0]:
        raise Fehler('the program with the check is not named once')
    bild, vermerk = (zahlen(w) for w, _ in nur('(u8,u32)', 2))
    bits = [w for w, _ in arten.get('u32', []) if '<<' in w]
    if len(bits) != 1 or not re.fullmatch(r'\s*1\s*<<\s*\d+\s*', bits[0]):
        raise Fehler('the bit is not named once')
    pruefung = [*bild, *vermerk, int(bits[0].split('<<')[1]), *sorted(zahlen(nur('&[usize]')[0][0]))]
    if any(c not in wem for c, *_ in stuecke):
        raise Fehler('an entry does not say which program it is for')
    genannt = [k for w, _ in arten.get('[&str]', []) for k in re.findall(r'"(\w+)"', w)]
    if sorted(genannt) != sorted(wem.values()):
        raise Fehler('the entries are not for the programs the file lists')
    t = schreiben([(k, *c, sorted((von, bis, w) for d, von, bis, w in stuecke if d == c), pruefung if c == code else None) for c, k in sorted(wem.items(), key=lambda x: x[1])],
                  'Made by Setup (tools/einrichten/korrekturen.py) from %s of the original WinMac %s.' % (PFAD, MARKE),
                  'That file is GPL-3.0-or-later and says whom the fixes come from. This one names programs of the game: it stays on this Mac.')
    lesen(t)                                                         # was hier herauskommt, muss auch das Programm nehmen
    return t


def summe(p):
    try:
        return hashlib.sha256(Path(p).read_bytes()).hexdigest()
    except OSError:
        return ''


def quellen():
    """Die Dateien des Originals, die es dafuer braucht: (Pfad, Groesse, Pruefsumme)"""
    return ((PFAD, BYTE, SUMME),)


def hinstellen(ziel, b):
    """Schreibt die Datei daneben: Erst fertig bekommt sie ihren Namen"""
    ziel = Path(ziel)
    ziel.parent.mkdir(parents=True, exist_ok=True)
    neu = ziel.with_name('.%s.%d.neu' % (ziel.name, os.getpid()))
    try:
        neu.write_bytes(b)
        os.replace(neu, ziel)
    finally:
        neu.unlink(missing_ok=True)


def machen(quelle, ziel):
    """Die Datendatei aus der Datei des Originals. Rueckgabe: wie viele Programme sie nennt"""
    if summe(quelle) != SUMME:
        raise Fehler('The file with the fixes is not the expected one (wrong checksum). It is not used.')
    b = umwandeln(Path(quelle).read_text(encoding='utf-8')).encode()
    if hashlib.sha256(b).hexdigest() != ERGEBNIS:
        raise Fehler('The fixes did not come out as expected. They are not used.')
    hinstellen(ziel, b)
    return len(lesen(b.decode()))


if __name__ == '__main__':
    try:
        if len(sys.argv) == 4 and sys.argv[1] == 'make':
            print('%d programs' % machen(sys.argv[2], sys.argv[3]))
        elif len(sys.argv) == 3 and sys.argv[1] == 'check':
            print('%d programs' % len(datei_lesen(sys.argv[2])))
        else:
            sys.exit(__doc__)
    except (Fehler, OSError) as e:
        sys.exit('error: %s' % e)
