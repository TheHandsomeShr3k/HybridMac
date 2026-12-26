# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Laufzeit fuer FSR 4, die ein WinMac auf diesem Mac schon hat.

AMDs Laufzeit darf nicht in diesem Repo stehen, und Setup laedt sie nicht. WinMac legt sie aber fuer sich ab, der Metal-Port mit seinem
eigenen Programm auch. Davon macht Setup eine Kopie in nur-lokal/fsr4. An der Quelle aendert sich nie etwas, und wer WinMac spaeter
loescht, behaelt FSR 4 hier."""
import hashlib
import json
import os
import re
import subprocess as sp
from pathlib import Path

import eigenes
from eigenes import Fehler

BAU = Path(__file__).resolve().parents[1]/'macos/fsr4/build.sh'
ABLAGE = Path(os.environ.get('WINMAC_HYBRID_LIBRARY') or Path.home()/'Library/Application Support')      # woanders nur in den Pruefungen
KOPF = ('src/fsr41x/fsr411_runtime.h', 'src/fsr411_runtime.h')        # an dieser Datei erkennt man die Fassung des Ports: ab 4.7, davor
GEMERKT = ('target/metal-fsr4/fsr4-root', 'target/metal-arm64-fsr4/fsr4-root')      # hier merkt sich WinMac, welche Laufzeit es benutzt
MODELL = 'fsr412_model'
NUR_M5 = 'This FSR 4 runtime only fits an M5 or newer: fsr411_simd.metal, its program for the chips before that, is missing. The port itself has it.'


def summe(p):
    try:
        return hashlib.sha256(p.read_bytes()).hexdigest()
    except (OSError, ValueError):                                     # ValueError: kein moeglicher Dateiname, etwa aus einem kaputten fsr4-root
        return None


def fassung(o):
    """Pruefsumme, die fuer genau eine Fassung des Ports steht, None = hier liegt keine Laufzeit"""
    return next((x for x in (summe(Path(o)/n) for n in KOPF) if x), None)


def fertig(o):
    """Ob alles da ist, was das Spiel bei 1080p braucht: der Quelltext, die gebauten Rechenschritte und die Zahlen des Modells"""
    b = Path(o)/'build'
    return bool(fassung(o)) and any(b.glob('fsr412_1080_di1_*_ae1_*/bindings.json')) and (b/'fsr412_native_1080').is_dir()


def bekannt(o):
    """Schneller Blick: Nennt build.sh diese Fassung? Jede Datei, die eingebaut wird, vergleicht erst kennt()."""
    return (fassung(o) or '-') in BAU.read_text(encoding='utf-8')


def _pruefen(o):
    return sp.run(['/bin/sh', BAU, '--check', o], capture_output=True, text=True, check=False, env=dict(os.environ, PATH='/usr/bin:/bin:/usr/sbin:/sbin'))


def kennt(o):
    return _pruefen(o).returncode == 0


def nur_ab_m5(o):
    """Fehlt hier nur das Rechenprogramm fuer die Chips vor dem M5? WinMacs eigene Kopie ist so. build.sh nennt die erste Datei, die nicht stimmt, und
    fragt nach dieser zuletzt und nur auf einem solchen Chip."""
    return _pruefen(o).stderr.strip().endswith('/fsr411_simd.metal')


def neueste(orte):
    """Die hoechste Nummer im Namen zuerst (…-v4.8 vor …-v4.7)"""
    return sorted(orte, key=lambda p: [int(x) for x in re.findall(r'\d+', (re.search(r'-v(\d+(?:\.\d+)*)$', p.name) or [''])[0])], reverse=True)


def hier():
    """Fertige Laufzeiten, die WinMac oder der Port selbst auf diesem Mac abgelegt hat. Dafuer fragt macOS nach keiner Erlaubnis."""
    return [o for o in [*neueste((ABLAGE/'WinMac').glob('*')), ABLAGE/'fsr4-native-macos'] if fertig(o) and bekannt(o)]


def aus(p):
    """Was als Laufzeit in Frage kommt, wenn ein Mensch diesen Ordner nennt: er selbst, einer darin, der private Ordner eines anderen Macs, oder
    die eines WinMac"""
    p = Path(p).expanduser()
    if not p.exists():
        raise Fehler('There is nothing at this place: %s' % p)
    p = p.resolve() if p.is_dir() else p.resolve().parent
    gemerkt = []
    for n in GEMERKT:
        try:
            gemerkt.append(Path((p/n).read_text(encoding='utf-8').strip()))
        except (OSError, ValueError):
            pass
    darin = [x for x in p.glob('*') if not eigenes.NICHT.fullmatch(x.name)]                             # nichts Halbes, und nichts, was Setup einmal weggelegt hat
    return [p, *[p.parent]*(p.name in ('src', 'build')), *gemerkt, *neueste(darin), *sorted(p.glob('nur?lokal*/fsr4')), *sorted(p.glob('*/nur?lokal*/fsr4')),
            *(hier() if (p/'tools/macos/fsr4').is_dir() else [])]


def beste(orte, name=''):
    """Die erste, die sich einbauen laesst, sonst ein Fehler mit dem Grund"""
    unfertig = None
    for o in orte:
        if not fassung(o):
            continue
        if fertig(o) and kennt(o):
            return o
        unfertig = unfertig or (NUR_M5 if fertig(o) and nur_ab_m5(o) else 'HybridMac does not know this version of the FSR 4 port. It knows 3.2, 4.7 and 4.8.' if fertig(o) else
                                'This is the FSR 4 port, but it is not prepared yet: the compiled steps in its folder build are missing. WinMac prepares it with '
                                'tools/macos/fsr4/install.sh. After that choose it here again.')
    raise Fehler(unfertig or 'There is no FSR 4 runtime in %s. Choose the folder that has src and build in it, a WinMac that has FSR 4, or the private folder of your other Mac.' % (name or 'this folder'))


def plaene(o):
    """Die Beschreibungen der Rechenschritte. Die mit _px2 braucht hier nichts."""
    alle = []
    for p in sorted((Path(o)/'build').glob('fsr412_*/bindings.json')):
        if p.parent.name.endswith('_px2'):
            continue
        try:
            plan = json.loads(p.read_text(encoding='utf-8'))
        except ValueError:
            plan = None
        if not isinstance(plan, dict):
            raise Fehler('This FSR 4 runtime is incomplete: %s cannot be read.' % p.relative_to(o))
        alle.append((p, plan))
    return alle


def gewichte(o, plan):
    """Wo die Zahlen eines Rechenschritts liegen: am genannten Ort oder in derselben Laufzeit, None = nirgends oder veraendert"""
    fest, soll = Path(str(plan.get('initializer'))), plan.get('initializer_sha256')
    return next((q for q in (fest, Path(o)/'build'/fest.parent.name/fest.name) if q.is_file() and soll in (None, summe(q))), None)


def gebaut(p, plan):
    """Ob neben der Beschreibung `p` jedes gebaute Programm liegt, das sie nennt. Sonst merkte es erst das Spiel, und es naehme still MetalFX."""
    schritte = plan.get('kernels')
    namen = [x.get('library') for x in schritte.values() if isinstance(x, dict)] if isinstance(schritte, dict) else []
    return all((p.parent/n).is_file() for n in namen if isinstance(n, str))


def ganz(o):
    """Ob sich jeder Rechenschritt lesen laesst, gebaut ist und seine Zahlen findet"""
    try:
        return fertig(o) and all(gewichte(o, plan) and gebaut(p, plan) for p, plan in plaene(o))
    except Fehler:
        return False


def enthalten(o, da):
    """Ob `da` ganz ist, dieselbe Fassung und schon alles von `o` hat"""
    return ganz(da) and fassung(o) == fassung(da) and all((Path(da)/n).is_file() for n in dateien(Path(o)))


def dateien(o):
    """Was HybridMac davon braucht, hoechstens ein paar MB. Die Programme des Ports, die Fassungen fuer andere Bildfehler und die Dateien, aus
    denen er alles gebaut hat, bleiben dort."""
    yield from (p.relative_to(o) for p in eigenes.dateien(o/'src'))
    for d in sorted((o/'build').glob('fsr412_*')):
        if d.name != MODELL and not d.name.endswith('_px2'):
            yield from (p.relative_to(o) for p in eigenes.dateien(d))


def kopieren(o, ziel, klon):
    """Eine Kopie, die ohne ihre Quelle auskommt. Die Rechenschritte nennen die Gewichte mit festem Ort, darum kommen auch die mit."""
    eigenes.kopieren(o, ziel, list(dateien(o)), klon)
    for _, plan in plaene(ziel):
        da = gewichte(o, plan)
        if not da:
            name = plan.get('initializer')
            raise Fehler('This FSR 4 runtime is incomplete: %s is missing or was changed.' % (Path(name).name if isinstance(name, str) else 'the place of its weights'))
        if not (ziel/'build'/MODELL/da.name).exists():
            eigenes.kopieren(da.parent, ziel/'build'/MODELL, [Path(da.name)], klon)
    einstellen(ziel, ziel)


def einstellen(o, ort):
    """Traegt in die Rechenschritte unter `o` ein, dass ihre Gewichte unter `ort` liegen"""
    for p, plan in plaene(o):
        name = Path(plan['initializer']).name
        neu = p.with_name(p.name+'.neu')
        neu.write_text(json.dumps(dict(plan, initializer=str(ort/'build'/MODELL/name), initializer_sha256=summe(o/'build'/MODELL/name)), indent=2, sort_keys=True)+'\n', encoding='utf-8')
        os.replace(neu, p)
