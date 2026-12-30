# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""--set NAME=VALUE bei start, check und show: einzelne Schalter des Spiels, von Hand und nur fuer diesen einen Aufruf. Gemerkt wird davon nichts. So kann jemand,
dem ein einzelner Schalter genannt wurde, genau den probieren, und das Protokoll der Sitzung nennt ihn (protokoll.py, set_by_hand).
Angenommen wird nur, was weder den Schutz noch die Einstellungen, einen Ort auf diesem Mac oder die vorbereiteten Shader beruehrt."""
import importlib.util
import re

from .orte import WERKSTATT, kennt_genau
from .umgebung import SCHUTZ, VERLANGT, WEITER

BEISPIEL = 'WINMAC_METAL_RT_TLAS_UNCHANGED_DIAG=1'
LAENGSTENS = 200        # Zeichen eines Werts
ORTE = re.compile(r'WINMAC_((\w+_)?(DIR|FILE|ROOT|DLL|LIB|PACK|LIST|LISTEN|SHOTS|DUMP|PTS)|METAL_CACHE|BIN|PHOTOS|TITLE_PROFILE|CODE_FIXES|KEY_BINDINGS|PAD_SETTINGS|PIPELINE_LOG|NATIVE_MSL|\w*SPLASH\w*)')
ANDERES = re.compile(r'WINMAC_(OFFSCREEN\w*|CODEX_\w*|LOCAL_REPLAY\w*|KEYS|PAD_SCRIPT|PROBE_FINISH|M4_PROF_TARGETS|SAVE\w*|\w+_CHILD|\w+_TEST|WARM_\w+|PREWARM|PREBUILD\w*|METAL_IR_ONLY)')


def _aendert_shader(name):
    """Koennte dieser Schalter aendern, wie Shader uebersetzt werden? Das weiss die Werkstatt (tools/shader-werkstatt/kern.py), und was sie nicht kennt, zaehlt mit"""
    s = importlib.util.spec_from_file_location('schalter_der_werkstatt', WERKSTATT/'kern.py')
    w = importlib.util.module_from_spec(s)
    s.loader.exec_module(w)
    return not (w.NUR_FAHRT.fullmatch(name) or name in w.WIE_FRUEHER or name in w.WIE_SONST)


def _dagegen(name, wert, hybrid):
    """Warum das nicht geht, in einem Satz, '' = es geht"""
    if len(wert) > LAENGSTENS or not wert.isprintable() and wert:
        return 'The value of %s has to fit in one line of at most %d characters, without control characters.' % (name, LAENGSTENS)
    if name in SCHUTZ or name in WEITER:
        return '%s is a part of the hang protection, and that stays as it is.' % name
    if name in VERLANGT:
        return '%s follows from your settings. Choose it in the window, or see ./Start.command start --help.' % name
    if ORTE.fullmatch(name) or '/' in wert or '\\' in wert:
        return '%s cannot be set to a file or a folder: only HybridMac itself says where something is.' % name
    if ANDERES.fullmatch(name):
        return '%s is for tests and other tools, not for playing.' % name
    dateien = [d for d in (hybrid.exe, hybrid.bruecke and hybrid.so) if d and d.is_file()]
    if not dateien:
        return 'HybridMac is not built on this Mac yet, so nothing here knows %s. ./Start.command setup builds it.' % name
    if not any(kennt_genau(d, name) for d in dateien):
        return 'The version in use does not know %s. Is there a typing error in the name, or is it from a newer update?' % name
    return '%s may change how shaders are made, and then the prepared ones would not fit. It cannot be set by hand.' % name if _aendert_shader(name) else ''


def lesen(worte, lage, wahl):
    """{Name: Wert} aus dem, was hinter jedem --set steht. Geht eines nicht, gilt keines, und der Fehler sagt warum"""
    aus = {}
    for wort in worte or ():
        name, gleich, wert = wort.partition('=')
        if not gleich or not re.fullmatch(r'WINMAC_[A-Z0-9_]+', name):
            raise ValueError('--set takes NAME=VALUE, and the name starts with WINMAC_ and has only capital letters, digits and underscores. For example: --set '+BEISPIEL)
        warum = '%s is there twice. Which value do you want?' % name if name in aus else _dagegen(name, wert, lage.orte.hybrid)
        if warum:
            raise ValueError(warum)
        aus[name] = wert
    if aus and wahl['version'] == 'original':
        raise ValueError('--set only works with HybridMac. The original does not get these switches.')
    return aus


def satz(gesetzt):
    return 'Set by hand, for this one time only: %s.' % ', '.join('%s=%s' % x for x in gesetzt.items()) if gesetzt else ''


def text(gesetzt, laenge=300):
    """Fuer Protokoll und Bericht, in einer Zeile. In einer Meldung bei GitHub ist nicht beliebig viel Platz, und in summary.json steht alles"""
    t = ', '.join('%s=%s' % x for x in (gesetzt or {}).items())
    return t if len(t) <= laenge else t[:laenge]+' …'
