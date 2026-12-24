# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Builds and runs beweis/beweis.m on this Mac and compares its answers with what the optimizers rely on.

  zeros       every kind of difference that never occurs on the chip the rules were written for must not occur here either
              (beweis/soll.json holds what may occur, measured on an M5 Pro)
  short       must be equal for all 2^32 numbers
  reciprocal  must be equal to the CPU's correctly rounded 1/x for all 2^32 numbers

A proof that is missing, fails or cannot run only means that the optimizer steps that need it are skipped on this Mac."""
import json
import subprocess as sp
import sys
from pathlib import Path

HIER = Path(__file__).resolve().parent
SYSENV = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL='C')
ARTEN = ('equal', 'zero sign', 'tiny', 'new NaN', 'NaN gone', 'other')


def bauen(ordner):
    ziel = Path(ordner)/'beweis'
    ziel.parent.mkdir(parents=True, exist_ok=True)
    r = sp.run(['/usr/bin/xcrun', '--sdk', 'macosx', 'clang', '-O2', '-fobjc-arc', '-framework', 'Foundation', '-framework', 'Metal',
                str(HIER/'beweis/beweis.m'), '-o', str(ziel)], capture_output=True, text=True, env=SYSENV, timeout=300)
    if r.returncode:
        raise OSError('the check could not be built: %s' % r.stderr.strip()[-300:])
    return ziel


def laufen(programm, was):
    r = sp.run([str(programm), was], capture_output=True, text=True, env=SYSENV, timeout=1200)
    aus = [json.loads(z) for z in r.stdout.splitlines() if z.startswith('{')]
    if r.returncode or not aus or any('error' in x for x in aus):
        raise OSError(next((x['error'] for x in aus if 'error' in x), 'it ended with code %s' % r.returncode))
    return aus


def werte_zeros(aus, soll):
    """Fehlt ein Kern oder kommt eine Abweichung vor, die es auf dem Chip der Regeln nicht gibt?"""
    da = {x['kernel']: [i for i, n in enumerate(x['counts']) if n and i] for x in aus}
    falsch = ['%s: missing' % k for k in soll if k not in da]
    falsch += ['%s: %s' % (k, ARTEN[i]) for k, arten in da.items() for i in arten if i not in soll.get(k, [])]
    return falsch


def beweisen(ordner):
    """({'zeros': bool, 'short': bool, 'reciprocal': bool}, {Name: Saetze})"""
    erg, text = {}, {}
    try:
        p = bauen(ordner)
    except (OSError, sp.SubprocessError) as e:
        return dict.fromkeys(('zeros', 'short', 'reciprocal'), False), {'build': [str(e)]}
    soll = json.loads((HIER/'beweis/soll.json').read_text(encoding='utf-8'))
    for was in ('zeros', 'short', 'reciprocal'):
        try:
            aus = laufen(p, was)
            if was == 'zeros':
                falsch = werte_zeros(aus, soll['zeros'])
            else:
                da = {x['kernel']: x for x in aus}
                falsch = ['%s: missing' % k for k in soll[was] if k not in da]
                falsch += ['%s: %d of %d different' % (k, x['different'], x['checked']) for k, x in da.items() if x['different'] or x['checked'] != 2**32]
        except (OSError, ValueError, KeyError, sp.SubprocessError) as e:
            falsch = [str(e)[:300]]
        erg[was], text[was] = not falsch, falsch or ['passed']
    p.unlink(missing_ok=True)
    return erg, text


if __name__ == '__main__':
    e, t = beweisen(sys.argv[1])
    print(json.dumps(dict(ergebnis=e, einzeln=t), indent=1))
