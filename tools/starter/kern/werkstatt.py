# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Verbindung zur Shader-Werkstatt (tools/shader-werkstatt). Sie uebersetzt die Shader der eigenen Spielkopie fuer genau die
Grafikkarte dieses Macs. Hier wird nur ihr Stand gelesen und ihr Befehl weitergereicht. Neben dem Spiel laeuft sie nie: Beide
nehmen dieselbe Sperre, starter.lock."""
import json
import os
import subprocess as sp
import sys
from pathlib import Path

DATEI = Path(__file__).resolve().parents[3]/'tools/shader-werkstatt/werkstatt.py'
BEFEHL = {'status': 'stand', 'all': 'alles', 'warm': 'vorwaermen'}


def _aufruf(orte, was, als_json):
    return [sys.executable, '-I', '-B', str(DATEI), BEFEHL[was]]+(['--json'] if als_json else [])


def _umgebung(orte):
    return dict(os.environ, WINMAC_HYBRID_PFADE=str(orte.ordner/'pfade.json'))


def stand(orte):
    """{ok, ready, total, done, small, unread, running, text, seconds, steps}; ok = falsch heisst: Die Werkstatt kann hier nichts sagen, `text` sagt warum.
    small: Es fehlt nur ein kleiner Teil; ready = 0 heisst dann, dass sie noch nicht weiss, wie viele es sind. unread: Eine neue Fassung hat das Paket noch
    nicht gelesen und kennt vielleicht mehr."""
    leer = dict(ok=False, ready=0, total=0, done=False, small=False, unread=False, running=False, seconds=0, steps=[])
    if not DATEI.is_file():
        return dict(leer, text='The shader workshop is not part of this copy yet.')
    if not orte.da:
        return dict(leer, text='Possible after Setup.')
    try:
        r = sp.run(_aufruf(orte, 'status', True), env=_umgebung(orte), capture_output=True, text=True, timeout=30)
        z = json.loads(r.stdout.strip().splitlines()[-1])
        schritte = [dict(id=str(s.get('id', '')), name=str(s.get('name', '')), ready=s.get('fertig') or 0, total=s.get('gesamt') or 0,
                         seconds=s.get('sekunden') or 0) for s in z.get('schritte') or ()]
        text, rest = str(z.get('text') or ''), z.get('rest_s')
        if rest:      # nur aus Zeiten, die sie auf diesem Mac selbst gemessen hat
            text += ' About %d min of work left, measured on this Mac.' % max(1, round(rest/60))
        return dict(ok=z.get('art') != 'error', ready=z.get('fertig') or 0, total=z.get('gesamt') or 0, done=bool(z.get('bereit')), small=bool(z.get('klein')),
                    unread=bool(z.get('ungelesen')), running=bool(z.get('laeuft')), text=text, seconds=round(sum(s['seconds'] for s in schritte)), steps=schritte)
    except (OSError, ValueError, IndexError, AttributeError, TypeError, sp.SubprocessError):
        return dict(leer, text='The shader workshop does not answer.')


def aufrufen(orte, was, als_json=False):
    """Ersetzt dieses Programm durch die Werkstatt. Ihre Meldungen und Strg+C gehen damit ohne Umweg."""
    if not DATEI.is_file():
        raise ValueError(stand(orte)['text'])
    sys.stdout.flush()
    os.execve(sys.executable, _aufruf(orte, was, als_json), _umgebung(orte))
