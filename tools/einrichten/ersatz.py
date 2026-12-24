#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""The replacement programs for ray tracing, built on this Mac.

The author of the original WinMac publishes their source (GPL-3.0-or-later). This repository contains none of it: Setup
asks, gets the folder from the original, checks it with one Git checksum and compiles it here with the shader compiler in
Apple's Game Porting Toolkit. Each program is built twice: as published, and rewritten for speed with the same results.

  ersatz.py build SOURCE TARGET --dxc HELPER [--jobs N]    SOURCE: shaders/replace of the original, TARGET: a new folder
  ersatz.py sum SOURCE                                     the Git checksum of a folder"""
import argparse
import hashlib
import os
import re
import shutil
import subprocess as sp
import sys
import tempfile
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

PFAD = 'shaders/replace'                                             # so heisst der Ordner im Original
BAUM = '2a1b71bf35ea5161584268a69f62c2229ac0c308'                    # seine Git-Pruefsumme im Original v0.1.1 (tools/update/base.json)
LADEN_MB, PROGRAMME = 6, 72
STUFEN = {'compute': 'cs_6_6', 'pixel': 'ps_6_6', 'vertex': 'vs_6_6', 'mesh': 'ms_6_6'}
SCHALTER = ['-HV', '2021', '-O3']
HALDE = 2097152                                                      # so viele Eintraege hat die Tafel der Bruecke (winmac_shader::emit::HEAP_VIEWS)
GROSS = 150*1024                                                     # ab hier braucht der Uebersetzer viel Speicher: nie zwei davon zugleich


class Fehler(Exception):
    pass


# ---- Pruefsumme eines Ordners, wie Git sie rechnet ------------------------------------------------------------------------
def git_summe(ordner):
    """Die Kennung, die Git diesem Ordner gibt. Eine Zahl fuer alle Dateien, ohne dass hier ein Name stehen muss."""
    teile = []
    for p in Path(ordner).iterdir():
        if p.is_symlink() or not (p.is_dir() or p.is_file()):
            raise Fehler('%s is neither a file nor a folder.' % p.name)
        if p.is_dir():
            teile.append((p.name.encode()+b'/', b'40000 '+p.name.encode()+b'\0'+bytes.fromhex(git_summe(p))))
        elif p.name != '.DS_Store':
            d = p.read_bytes()
            teile.append((p.name.encode(), b'100644 '+p.name.encode()+b'\0'+hashlib.sha1(b'blob %d\0' % len(d)+d).digest()))
    d = b''.join(x for _, x in sorted(teile))
    return hashlib.sha1(b'tree %d\0' % len(d)+d).hexdigest()


def echt(ordner):
    try:
        return Path(ordner).is_dir() and git_summe(ordner) == BAUM
    except (Fehler, OSError):
        return False


def holen(git, adresse, marke, ziel):
    """Nur diesen Ordner aus dem Original laden (Git, ohne Verlauf). git(ordner, *worte) ruft Git auf und meldet Fehler selbst."""
    ziel = Path(ziel)
    ziel.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ziel.parent, suffix='.wird') as t:
        git(t, 'init', '--quiet')
        git(t, 'remote', 'add', 'origin', adresse)
        git(t, 'fetch', '--quiet', '--depth', '1', '--filter=blob:none', 'origin', 'refs/tags/%s' % marke)
        git(t, 'checkout', '--quiet', 'FETCH_HEAD', '--', PFAD)
        if not echt(Path(t)/PFAD):
            raise Fehler('The loaded folder is not the expected one (wrong checksum). It is not used.')
        shutil.rmtree(ziel, ignore_errors=True)
        os.replace(Path(t)/PFAD, ziel)


# ---- Schnellere Fassung: gleiche Rechnung, weniger Lesen --------------------------------------------------------------------
# Unsere Bruecke fuellt zwei Tafeln der veroeffentlichten Programme immer gleich: t253 nur mit Nullen, t252 mit "Eintrag i ist i"
# (crates/winmac-gpu/src/shader_replace.rs). Statt sie zu lesen, rechnen die Programme den Wert aus. Dazu vier Umformungen, die
# nichts am Ergebnis aendern: aufeinanderfolgende Einzellesungen als eine, nie gelesene Zwischenspeicher weg, leere Warteschleifen
# der Strahlenabfrage als ein Aufruf, die Nummer im Verbund direkt statt gezaehlt.
HILFEN = '''
#ifdef WINMAC_FAST_TABLES
uint winmac_zero_shift(uint byte_offset) { return 0u; }
uint2 winmac_zero_shift2(uint byte_offset) { return uint2(0u, 0u); }
uint3 winmac_zero_shift3(uint byte_offset) { return uint3(0u, 0u, 0u); }
uint4 winmac_zero_shift4(uint byte_offset) { return uint4(0u, 0u, 0u, 0u); }
uint winmac_table_list_load(uint byte_offset)
{
    uint idx = byte_offset >> 2u;
    return (idx < WINMAC_VIEW_HEAP_SIZE) ? idx : 0u;
}
uint2 winmac_table_list_load2(uint o) { return uint2(winmac_table_list_load(o), winmac_table_list_load(o + 4u)); }
uint3 winmac_table_list_load3(uint o) { return uint3(winmac_table_list_load2(o), winmac_table_list_load(o + 8u)); }
uint4 winmac_table_list_load4(uint o) { return uint4(winmac_table_list_load2(o), winmac_table_list_load2(o + 8u)); }
#endif
'''
NAME = re.compile(r'[A-Za-z_][A-Za-z0-9_]*')
PUFFER = re.compile(r'(?m)^[ \t]*ByteAddressBuffer ([A-Za-z0-9_]+)[^\n]*register\((t25[23]), space1\)')
VEKTOR = re.compile(r'(?<![A-Za-z0-9_])uint([234])\(')
KLAMMER = re.compile(r'[()]')
ZAEHLEN = 'countbits((WaveGetLaneIndex() >= 32u) ? 4294967295u : ((1u << (WaveGetLaneIndex() & 31u)) - 1u))'


def zeilen(t):
    z = t.split('\n')
    return z[:-1] if z[-1] == '' else z


def zusammen(z, vorher):
    return '\n'.join(z)+('\n' if vorher.endswith('\n') else '')


def argumente(s):
    aus, tiefe, ab = [], 0, 0
    for i, c in enumerate(s):
        if c == '(':
            tiefe += 1
        elif c == ')':
            tiefe = max(0, tiefe-1)
        elif c == ',' and not tiefe:
            aus.append(s[ab:i].strip())
            ab = i+1
    return aus+[s[ab:].strip()]


def ohne_klammern(s):
    while True:
        s = s.strip()
        if not (s.startswith('(') and s.endswith(')')):
            return s
        tiefe = 0
        for m in KLAMMER.finditer(s):
            tiefe += 1 if m[0] == '(' else -1
            if not tiefe:
                if m.start() != len(s)-1:
                    return s
                break
        if tiefe:
            return s
        s = s[1:-1]


def stelle(s):
    """'name + 8u + 4u' -> ('name', 12), sonst None"""
    t = [x.strip() for x in s.split(' + ')]
    if not NAME.fullmatch(t[0]) or not all(re.fullmatch(r'\d+u?', x) for x in t[1:]):
        return None
    n = sum(int(x.rstrip('u')) for x in t[1:])
    return (t[0], n) if n < 2**32 else None


def eine_lesung(innen, n):
    """Die n Werte in uintN(...) stehen im selben Puffer direkt hintereinander: dann eine Lesung, sonst None"""
    if '.Load<uint>(' not in innen and '.Load(' not in innen:
        return None
    a = argumente(innen)
    if len(a) != n:
        return None
    teile = []
    for x in map(ohne_klammern, a):
        wort = '.Load<uint>(' if '.Load<uint>(' in x else '.Load('
        i = x.rfind(wort)
        if i < 0 or not x.endswith(')'):
            return None
        teile.append((x[:i].strip(), x[i+len(wort):-1].strip()))
    puffer, erste = teile[0]
    if any(p != puffer for p, _ in teile):
        return None
    huelle, innere = None, erste
    for w in ('shifted(', 'shifted_by('):
        if erste.startswith(w) and erste.endswith(')'):
            b = argumente(erste[len(w):-1])
            if len(b) == 2:
                huelle, innere = (w, b[0]), b[1]
            break
    neu = '%s.Load%d(%s)' % (puffer, n, erste)
    if puffer == 'rt_pool' and huelle is None and stelle(erste):
        name, ab = stelle(erste)
        if all(stelle(o) == (name, ab+4*k) for k, (_, o) in enumerate(teile)):
            return neu
    if not innere.endswith(' * 4 + 0') or not NAME.fullmatch(innere[:-8].strip()):
        return None
    for k, (_, o) in enumerate(teile[1:], 1):
        soll = '(%s + %du) * 4 + 0' % (innere[:-8].strip(), k)
        if o != ('%s%s, %s)' % (*huelle, soll) if huelle else soll):
            return None
    return neu


def lesungen_buendeln(t):
    aus, ab, suche = [], 0, 0
    while True:
        m = VEKTOR.search(t, suche)
        if not m:
            return ''.join(aus)+t[ab:]
        tiefe, ende = 1, None
        for k in KLAMMER.finditer(t, m.end()):
            tiefe += 1 if k[0] == '(' else -1
            if not tiefe:
                ende = k.end()
                break
        neu = eine_lesung(t[m.end():ende-1], int(m[1])) if ende else None
        if neu:
            aus += [t[ab:m.start()], neu]
            ab = suche = ende
        else:
            suche = m.start()+1


def drei_lesungen(t):
    """Drei Zeilen 'uint a = rt_pool.Load(x + N);' mit +0, +4, +8 -> eine Lesung"""
    def zerlege(z):
        m = re.fullmatch(r'(\s*)uint ([A-Za-z_][A-Za-z0-9_]*) = (.*);\s*', z)
        r = ohne_klammern(m[3]) if m else ''
        if not (r.startswith('rt_pool.Load(') and r.endswith(')')):
            return None
        innen = r[13:-1].strip()
        s = stelle(innen)
        return (m[1], m[2], innen, *s) if s else None
    z, aus, i, nr = zeilen(t), [], 0, 0
    while i < len(z):
        d = [zerlege(x) if 'rt_pool.Load(' in x else None for x in z[i:i+3]]
        if len(d) == 3 and all(d) and d[0][0] == d[1][0] == d[2][0] and d[0][3] == d[1][3] == d[2][3] and (d[1][4], d[2][4]) == (d[0][4]+4, d[0][4]+8):
            v = '_fast_pool_%d' % nr
            nr += 1
            aus.append('%suint3 %s = rt_pool.Load3(%s);' % (d[0][0], v, d[0][2]))
            aus += ['%suint %s = %s.%s;' % (d[0][0], x[1], v, c) for x, c in zip(d, 'xyz')]
            i += 3
        else:
            aus.append(z[i])
            i += 1
    return zusammen(aus, t)


def tote_speicher(t):
    """Gemeinsame Felder, in die nur Konstanten geschrieben werden und die niemand liest"""
    z, tot = zeilen(t), []
    for x in z:
        m = re.fullmatch(r'\s*groupshared uint (_\d+)\[512\];\s*', x)
        if not m:
            continue
        wort = re.compile(r'(?<![A-Za-z0-9_])%s(?![A-Za-z0-9_])' % m[1])
        stellen = [y for y in z if y is not x and wort.search(y)]
        if all((s := re.fullmatch(r'\s*%s\[(.*?)\] = \d+u?;\s*' % m[1], y)) and not wort.search(s[1]) for y in stellen):
            tot.append(wort)
    return zusammen([x for x in z if not any(w.search(x) for w in tot)], t) if tot else t


def abfragen_einmal(t):
    """Eine Strahlenabfrage ohne durchsichtige und ohne eigene Formen ist nach dem ersten Proceed() fertig: leere Schleifen darum sind ein Aufruf"""
    fertig = set()
    for m in re.finditer(r'(?m)^\s*(?:static )?RayQuery<([^>]*)>\s*([A-Za-z_][A-Za-z0-9_]*)\s*;\s*$', t):
        if 'RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES' in m[1] and ('RAY_FLAG_FORCE_OPAQUE' in m[1] or 'RAY_FLAG_CULL_NON_OPAQUE' in m[1]):
            fertig.add(m[2])
    if not fertig:
        return t
    z, aus, sonst, i = zeilen(t), [], [], 0
    while i < len(z):
        s = z[i].strip()
        if s.startswith('#if'):
            sonst.append(False)
        elif s == '#else' and sonst:
            sonst[-1] = True
        elif s == '#endif' and sonst:
            sonst.pop()
        rand = z[i][:len(z[i])-len(z[i].lstrip())]
        if not any(sonst):
            m = re.fullmatch(r'([A-Za-z_][A-Za-z0-9_]*) = (.+)\.Proceed\(\);', z[i+2].strip()) if s == 'do' and i+3 < len(z) else None
            if m and m[2] in fertig and z[i+1].strip() == '{' and z[i+3].strip() == '} while (%s);' % m[1]:
                aus.append('%s%s = %s.Proceed();' % (rand, m[1], m[2]))
                i += 4
                continue
            m = re.fullmatch(r'while \((.+)\.Proceed\(\)\)', s)
            if m and m[1] in fertig and i+2 < len(z) and z[i+1].strip() == '{' and z[i+2].strip() == '}':
                aus.append('%s%s.Proceed();' % (rand, m[1]))
                i += 3
                continue
        aus.append(z[i])
        i += 1
    return zusammen(aus, t)


def schneller(t):
    paare = [('view_shifts', 'winmac_zero_shift')]+[(m[1], 'winmac_zero_shift' if m[2] == 't253' else 'winmac_table_list_load') for m in PUFFER.finditer(t)]
    for name, neu in paare:
        for alt, zahl in (('.Load<uint4>(', '4('), ('.Load4(', '4('), ('.Load<uint3>(', '3('), ('.Load3(', '3('),
                          ('.Load<uint2>(', '2('), ('.Load2(', '2('), ('.Load<uint>(', '('), ('.Load(', '(')):
            t = t.replace(name+alt, neu+zahl)
    return abfragen_einmal(tote_speicher(drei_lesungen(lesungen_buendeln(t)))).replace(ZAEHLEN, 'WaveGetLaneIndex()')


# ---- Uebersetzen ----------------------------------------------------------------------------------------------------------
def schnelle_quelle(quelle, ziel):
    """Eine zweite Fassung des ganzen Ordners, umgeschrieben. Die Hilfsrechnungen stehen am Ende der gemeinsamen Kopfdatei."""
    for p in sorted(Path(quelle).rglob('*.hlsl*')):
        q = Path(ziel)/p.relative_to(quelle)
        q.parent.mkdir(parents=True, exist_ok=True)
        t = p.read_text(encoding='utf-8')
        if p.name == 'view_heap_layout.hlsli':
            kopf, schluss, rest = t.rpartition('#endif')
            q.write_text(kopf+HILFEN+schluss+rest, encoding='utf-8')
        else:
            q.write_text(schneller(t), encoding='utf-8')


def bauen(quelle, ziel, dxc, env=None, zugleich=None, sag=lambda fertig, gesamt: None):
    """Uebersetzt den Ordner quelle nach ziel: KENNUNG.STUFE.dxil, dazu .m5opt.dxil (die schnellere Fassung) und die Beschreibungen daneben."""
    quelle, ziel = Path(quelle), Path(ziel)
    ziel.mkdir(parents=True)
    halt, sperre, zahl = threading.Event(), threading.Lock(), [0]
    with tempfile.TemporaryDirectory(dir=ziel.parent, suffix='.wird') as t:
        schnell = Path(t)/'fast'
        schnelle_quelle(quelle, schnell)
        arbeit, namen = [], set()
        for p in sorted(quelle.rglob('*')):
            m = re.fullmatch(r'([0-9a-f]{16}\.(compute|pixel|vertex|mesh))\.(hlsl|views|interface)', p.name)
            if not m:
                continue
            if p.name in namen:
                raise Fehler('Two files in the source folder have the same name.')
            namen.add(p.name)
            if m[3] != 'hlsl':
                shutil.copyfile(p, ziel/p.name)
                continue
            for q, ende, mehr in ((p, '.dxil', []), (schnell/p.relative_to(quelle), '.m5opt.dxil', ['-DWINMAC_FAST_TABLES=1'])):
                arbeit.append((q, ziel/(m[1]+ende), STUFEN[m[2]], mehr))
        if not arbeit:
            raise Fehler('There is no shader source in this folder.')

        def eins(x):
            q, z, stufe, mehr = x
            if halt.is_set():
                return
            teil = z.with_name(z.name+'.part')
            r = sp.run([str(c) for c in (dxc, '-T', stufe, '-E', 'main', '-Fo', teil, q, *SCHALTER, *mehr, '-DWINMAC_VIEW_HEAP_SIZE=%du' % HALDE)],
                       env=env, stdin=sp.DEVNULL, capture_output=True, text=True, errors='replace', timeout=900)
            if r.returncode or not teil.is_file():
                halt.set()
                raise Fehler('The shader compiler failed (code %d): %s' % (r.returncode, ' '.join((r.stderr or r.stdout).split())[-300:]))
            os.replace(teil, z)
            with sperre:
                zahl[0] += 1
                sag(zahl[0], len(arbeit))
        gross = [x for x in arbeit if x[0].stat().st_size > GROSS]
        klein = [x for x in arbeit if x[0].stat().st_size <= GROSS]
        with ThreadPoolExecutor(max(1, (zugleich or max(2, (os.cpu_count() or 4)//3))-1)) as viele, ThreadPoolExecutor(1) as einer:
            try:
                for f in [*map(lambda x: einer.submit(eins, x), gross), *map(lambda x: viele.submit(eins, x), klein)]:
                    f.result()
            except BaseException:
                halt.set()
                raise
    return len(arbeit)//2


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('tun', choices=['build', 'sum'])
    ap.add_argument('quelle')
    ap.add_argument('ziel', nargs='?')
    ap.add_argument('--dxc')
    ap.add_argument('--jobs', type=int)
    a = ap.parse_args()
    if a.tun == 'sum':
        print(git_summe(a.quelle))
        return 0
    if not a.ziel or not a.dxc:
        ap.error('build needs TARGET and --dxc')
    try:
        n = bauen(a.quelle, a.ziel, a.dxc, dict(os.environ), a.jobs, lambda f, g: print('\r%d of %d' % (f, g), end='', file=sys.stderr, flush=True))
    except Fehler as e:
        print('\nerror: %s' % e, file=sys.stderr)
        return 1
    print('\n%d programs' % n, file=sys.stderr)
    return 0


if __name__ == '__main__':
    sys.exit(main())
