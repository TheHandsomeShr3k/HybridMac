# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Der Zaun von macOS um das Spiel: kein Netz, lesen nur, was es braucht, schreiben nur in die Kopien dieses Laufs.
Zum Netz gehoert auch der Namensdienst: Wine fragt beim Start nach dem Namen des eigenen Macs. Ohne diese Zeile zeigt macOS beim
ersten Start ein Fenster (Geraete im lokalen Netz suchen?), und Wine wartet eine halbe Minute auf eine Antwort."""
import os
import subprocess as sp
from pathlib import Path

from .kopie import SYSENV, muss

NETZ = '(deny network-outbound (remote ip "*:*") (literal "/private/var/run/mDNSResponder"))(deny network-inbound (local ip "*:*"))'
PROBE = '''set -eu
verboten=$1; aussen=$2; innen=$3; shift 3
for datei in "$@"; do [ -r "$datei" ] || exit 6; done
if /bin/cat "$verboten" >/dev/null 2>&1; then exit 7; fi
( : > "$aussen" ) 2>/dev/null && exit 8
: > "$innen"
'''


def sauber(p):
    """Ein Pfad, der im Regelwerk und unter Wine eindeutig ist."""
    return p.is_absolute() and p.resolve() == p and not any(z in str(p) for z in '\\"\n\r')


def darf_lesen(lage, wahl):
    """(Ordner, einzelne Dateien), die das Spiel lesen darf."""
    orte, f = lage.orte, lage.orte.fassung(wahl['version'])
    ordner = [f.wine, f.bruecke, orte.spiel]
    if wahl['fsr4'] == 'on':
        ordner.append(orte.fsr4)
    if wahl['raytracing'] == 'on':
        ordner.append(orte.ersatz)
    eigene = [p for p in (*map(orte.titel_datei, ('titel.toml', 'schattenliste.txt')), orte.korrekturen) if p]
    return ordner, [f.exe, orte.msc]+([orte.paket] if orte.paket_da() else [])+eigene


def pfade_ok(lage, wahl):
    ordner, dateien = darf_lesen(lage, wahl)
    haus = Path.home().resolve()
    muss(all(sauber(p) for p in (*ordner, *dateien, lage.orte.laeufe)), 'A folder has characters in its name that do not work here.')
    muss(not any(haus == p or haus.is_relative_to(p) for p in ordner),
         'One of the folders is your whole home folder. Please put the game files into a folder of their own.')


def nur_netz():
    """Fuer das Original: Es darf alles, was es sonst auch darf, nur nicht ins Netz."""
    return ['/usr/bin/sandbox-exec', '-p', '(version 1)(allow default)'+NETZ]


def bauen(run, lage, wahl):
    """Schreibt das Regelwerk in den Laufordner und prüft es mit einem kleinen Programm. Rückgabe: Anfang des Startbefehls."""
    w, pts, haus = run/'Spielkopie', run/'frames.pts', Path.home().resolve()
    tmp = Path(sp.check_output(['/usr/bin/getconf', 'DARWIN_USER_TEMP_DIR'], env=SYSENV, text=True).strip()).resolve().parent
    muss(tmp.is_relative_to('/private/var/folders') and len(tmp.name) > 10, 'The folder for temporary files is not valid.')
    ordner, dateien = darf_lesen(lage, wahl)
    pfade_ok(lage, wahl)
    muss(all(sauber(p) for p in (w, pts, tmp, haus)), 'Unexpected path.')
    lesen = ' '.join(['(subpath "%s")' % p for p in (w, *ordner)]+['(literal "%s")' % p for p in (*dateien, pts)])
    regeln = run/'Spiel.sb'
    with regeln.open('x', encoding='utf-8') as aus:
        aus.write('''(version 1)
(allow default)
%s
(deny file-read-data (subpath "/Users") (subpath "/Volumes") (subpath "%s"))
(deny file-write* (subpath "/"))
(allow file-read* file-read-data file-map-executable %s)
(allow file-write* (subpath "%s") (literal "%s") (subpath "/private/tmp/.wine-%d") (subpath "/dev") (subpath "%s"))
(deny file-read-data file-write* (subpath "%s/.ssh") (subpath "%s/Library/Keychains"))
''' % (NETZ, haus, lesen, w, pts, os.getuid(), tmp, haus, haus))
    args = ['/usr/bin/sandbox-exec', '-f', str(regeln)]
    aussen, innen = run/'zaun-offen', w/'bereit'
    muss(not aussen.exists() and not aussen.is_symlink(), 'Unexpected test file.')
    f = lage.orte.fassung(wahl['version'])
    probe = [f.so, f.exe, lage.orte.spiel_exe, lage.orte.msc]
    if wahl['fsr4'] == 'on':
        probe += sorted((lage.orte.fsr4/'build').glob('*/bindings.json'))[:1]
    probe += [p for p in (lage.orte.paket if lage.orte.paket_da() else None, lage.orte.korrekturen) if p]
    # Eine Datei, die gesperrt sein muss. Liegt das Repo ausserhalb der gesperrten Bereiche, nehmen wir die eigene pfade.json.
    verboten = next((p for p in (Path(__file__).resolve(), lage.orte.ordner/'pfade.json')
                     if any(p.is_relative_to(x) for x in ('/Users', '/Volumes', haus))), '/dev/null/nichts')
    r = sp.run(args+['/bin/sh', '-c', PROBE, 'probe', str(verboten), str(aussen), str(innen), *map(str, probe)],
               cwd=w, env=SYSENV, timeout=8)
    muss(r.returncode == 0 and innen.is_file() and not aussen.exists(),
         'The sandbox around the game does not work as expected (code %d), so nothing starts.' % r.returncode)
    return args
