# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die dritte Fassung: das unveraenderte WinMac seines Autors, daneben installiert (tools/update). Es laeuft mit seinen eigenen
Vorgaben (nur Zwischenbilder sind aus, wie hier von sich aus), eigenem Wine-Profil, eigenem Shader-Speicher und eigenem Ort
fuer Spielstaende (eine Kopie, nie der echte). Nur das Netz ist zu, wie bei unseren Fassungen (zaun.py sagt, warum).
Es hat keinen Schutz gegen eine haengende Grafikkarte: Der Starter beendet es nur, wenn es selbst einen Grafikfehler meldet."""
import json
import os
import pwd
from pathlib import Path

from . import spiel, zaun
from .staende import Staende

OHNE_SCHUTZ = 'The original has no protection against a hanging graphics chip. The starter only closes it when it reports an error itself.'


def ordner(orte):
    return orte.ordner/'original'


def stand(orte):
    """{tag, commit, ordner, fertig} aus original.json, {} = nicht installiert."""
    try:
        z = json.loads((ordner(orte)/'original.json').read_text(encoding='utf-8'))
        return z if isinstance(z, dict) and (ordner(orte)/z['ordner']/'tools/macos/repro-native.sh').is_file() else {}
    except (OSError, ValueError, KeyError, TypeError):
        return {}


def baum(orte):
    return ordner(orte)/stand(orte)['ordner']


def fehlt(orte):
    z = stand(orte)
    if not z:
        return 'Not installed. In Terminal: tools/update/update.py original install'
    if not z.get('fertig'):
        return 'Its setup has not finished yet.'
    for p in ('target/wine-cx/bin/wine', 'target/metal/x86_64-windows/winmac_metal.dll'):
        if not (baum(orte)/p).is_file():
            return 'Its setup is incomplete (%s is missing).' % Path(p).name
    return spiel.pruefen(orte.spiel_exe)


def umgebung(orte, wahl):
    """Nur das System, die Konsole und keine Zwischenbilder. Alles andere stellt das Original selbst ein."""
    from .umgebung import NUR_ECHTE, win
    ich = pwd.getpwuid(os.getuid())
    return dict(PATH='/opt/homebrew/opt/rustup/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin', LANG='en_US.UTF-8', HOME=ich.pw_dir,
                USER=ich.pw_name, LOGNAME=ich.pw_name, TMPDIR=os.environ.get('TMPDIR', '/tmp/'),
                WINMAC_CONSOLE='series-s' if wahl['console'] == 's' else 'series-x', WINMAC_DATA_DIR=win(ordner(orte)/'data'), **NUR_ECHTE)


def befehl(orte):
    return zaun.nur_netz()+['/bin/bash', str(baum(orte)/'tools/macos/repro-native.sh'), str(orte.spiel_exe)]


def spielstand(orte):
    """(Quelle, Ziel): Beim ersten Mal bekommt das Original eine Kopie des Spielstands, danach gehoert der Ort ihm allein."""
    ziel, quelle = ordner(orte)/'data'/spiel.spielstand_ort(orte.spiel), Staende(orte).original
    return (quelle, ziel) if quelle and not ziel.exists() else (None, ziel)
