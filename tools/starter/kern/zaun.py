# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Der Zaun von macOS um das Spiel: kein Netz, lesen nur, was es braucht, schreiben nur in die Kopien dieses Laufs und Fotos in ihren Ordner (orte.fotos).
Zum Netz gehoert auch der Namensdienst: Wine fragt beim Start nach dem Namen des eigenen Macs. Ohne diese Zeile zeigt macOS beim
ersten Start ein Fenster (Geraete im lokalen Netz suchen?), und Wine wartet eine halbe Minute auf eine Antwort."""
import os
import subprocess as sp
from pathlib import Path

from . import controller, spiel, tasten
from .kopie import SYSENV, muss
from .umgebung import schattenliste

NETZ = '(deny network-outbound (remote ip "*:*") (literal "/private/var/run/mDNSResponder"))(deny network-inbound (local ip "*:*"))'
# Jede Datei wird wirklich geoeffnet, wie es das Spiel tut. [ -r ] fragt nur, und eine Frage beantwortet macOS nicht unbedingt so wie den Versuch
PROBE = '''set -eu
verboten=$1; aussen=$2; innen=$3; shift 3
n=0
for datei in "$@"; do ( : < "$datei" ) 2>/dev/null || { echo "$n"; exit 6; }; n=$((n+1)); done
if /bin/cat "$verboten" >/dev/null 2>&1; then exit 7; fi
( : > "$aussen" ) 2>/dev/null && exit 8
: > "$innen"
'''


def sauber(p):
    """Ein Pfad, der im Regelwerk und unter Wine eindeutig ist."""
    return p.is_absolute() and p.resolve() == p and not any(z in str(p) for z in '\\"\n\r')


def darf_lesen(lage, wahl):
    """(Ordner, einzelne Dateien), die das Spiel lesen darf."""
    orte, f = lage.orte, lage.orte.hybrid
    ordner = [f.wine, f.bruecke, orte.spiel]
    if wahl['fsr4'] == 'on':
        ordner.append(orte.fsr4)
    if wahl['raytracing'] == 'on':
        ordner.append(orte.ersatz)
    if lage.redstone:           # auch ohne die Wahl: F10 schaltet im Spiel um
        ordner.append(lage.redstone)
    eigene = [p for p in (orte.gepackt(), orte.notizen, schattenliste(lage), orte.korrekturen) if p]
    return ordner, [f.engine_exe(wahl.get('engine', 'hybrid')), orte.msc]+eigene


def pfade_ok(lage, wahl):
    ordner, dateien = darf_lesen(lage, wahl)
    haus = Path.home().resolve()
    muss(all(sauber(p) for p in (*ordner, *dateien, lage.orte.laeufe)), 'A folder has characters in its name that do not work here.')
    muss(not any(haus == p or haus.is_relative_to(p) for p in ordner),
         'One of the folders is your whole home folder. Please put the game files into a folder of their own.')


def woran(p, spielordner):
    """Warum das Spiel eine Datei nicht lesen kann, in einem Satz. Der Starter steht nicht im Zaun. Geht es bei ihm auch nicht, ist sein Fehler der Grund. Das Spiel an einen
    anderen Ort zu legen, hilft nur bei seinen eigenen Dateien."""
    try:
        with open(p, 'rb') as h:
            h.read(1)
    except FileNotFoundError:
        return 'It is not there any more. If it is on another drive, connect that drive.'
    except PermissionError as err:
        return spiel.verwehrt(err)
    except OSError as err:
        return 'macOS says: %s.' % (err.strerror or err)
    satz = 'HybridMac can read it, but not from inside the sandbox around the game. Restart HybridMac and try again.'
    return satz if not p.is_relative_to(spielordner) else (
        satz+' If that does not help, put the game into a folder of its own in your home folder, not into Desktop, Documents or Downloads, and choose it again.')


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
    lesen = ' '.join(['(subpath "%s")' % p for p in (w, *ordner)]+['(literal "%s")' % p for p in (*dateien, pts, run/tasten.FUERS_SPIEL, run/controller.FUERS_SPIEL)])
    regeln = run/'Spiel.sb'
    with regeln.open('x', encoding='utf-8') as aus:
        aus.write('''(version 1)
(allow default)
%s
(deny file-read-data (subpath "/Users") (subpath "/Volumes") (subpath "%s"))
(deny file-write* (subpath "/"))
(allow file-read* file-read-data file-map-executable %s)
(allow file-write* (subpath "%s") (literal "%s") (subpath "/private/tmp/.wine-%d") (subpath "/dev") (subpath "%s")%s)
(deny file-read-data file-write* (subpath "%s/.ssh") (subpath "%s/Library/Keychains"))
''' % (NETZ, haus, lesen, w, pts, os.getuid(), tmp, ' (subpath "%s")' % lage.orte.fotos if lage.orte.fotos else '', haus, haus))
    args = ['/usr/bin/sandbox-exec', '-f', str(regeln)]
    aussen, innen = run/'zaun-offen', w/'bereit'
    muss(not aussen.exists() and not aussen.is_symlink(), 'Unexpected test file.')
    f = lage.orte.hybrid
    exe = f.engine_exe(wahl.get('engine', 'hybrid'))
    probe = [('the graphics bridge', f.so), ('the selected engine', exe), ("the game's own program", lage.orte.spiel_exe), ("Apple's shader converter", lage.orte.msc)]
    if wahl['fsr4'] == 'on':
        probe += [('the FSR 4 runtime', p) for p in sorted((lage.orte.fsr4/'build').glob('*/bindings.json'))[:1]]
    if lage.redstone:
        probe.append(('the files of AMD Redstone', lage.redstone/'redstone.json'))
    probe += [(n, p) for n, p in (('the packed shader file', lage.orte.gepackt()), ('the fixes for water and fog', lage.orte.korrekturen)) if p]
    # Eine Datei, die gesperrt sein muss. Liegt das Repo ausserhalb der gesperrten Bereiche, nehmen wir die eigene pfade.json.
    verboten = next((p for p in (Path(__file__).resolve(), lage.orte.ordner/'pfade.json')
                     if any(p.is_relative_to(x) for x in ('/Users', '/Volumes', haus))), '/dev/null/nichts')
    r = sp.run(args+['/bin/sh', '-c', PROBE, 'probe', str(verboten), str(aussen), str(innen), *(str(p) for _, p in probe)],
               cwd=w, env=SYSENV, timeout=60, stdout=sp.PIPE, text=True)        # so lange, falls macOS gerade fragt, ob wir hier lesen duerfen
    if r.returncode == 6:
        wer, wo = probe[int(r.stdout)]
        muss(False, 'The game cannot read %s (%s), so nothing starts (code 6). %s' % (wer, wo.name, woran(wo, lage.orte.spiel)))
    muss(r.returncode == 0 and innen.is_file() and not aussen.exists(),
         'The sandbox around the game does not work as expected (code %d), so nothing starts.' % r.returncode)
    return args
