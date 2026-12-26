# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Alles, was das Fenster zeigt, als ein JSON-Objekt. Die App rechnet nichts selbst, darum sagen App und Terminal dasselbe."""
import time

from . import benchmark, lauf, optionen as o, original, popups, profile, protokoll, spiel, tasten, umgebung, umstieg, wache
from .lage import REPO
from .staende import Staende, datum


def zur_wahl(x, wahl, lage):
    """Das Original steht nur da, wenn es hier eingerichtet wurde (oder noch gewaehlt ist, dann grau und mit dem Grund)."""
    return [w for w in x.werte if w.id != 'original' or wahl['version'] == 'original' or original.stand(lage.orte)]


def knoepfe(x, wahl, lage):
    """Was das Fenster unter einer Option anbietet, die nicht geht. `buttons`: holt, was zu FSR 4 fehlt [{title, folder}]. `instead`: stellt eine andere
    Option um, so wie ein Klick auf sie {title, option, value}: Mit Series S ist bei den Groessen nichts zu waehlen, und die Konsole steht auf einer anderen
    Seite. Beides getrennt, denn nach einem Update fragt noch das alte Fenster diesen Kern, und fuer das holt jeder Knopf in `buttons` FSR 4."""
    s = x.id == 'output' and (wahl['console'], wahl['version']) == ('s', 'hybrid') and not o.sperre('console', 'x', wahl, lage)
    return dict(buttons=lage.fsr4_wege(wahl) if x.id == 'fsr4' else [], instead=dict(title='Use Series X', option='console', value='x') if s else None)


def option(x, wahl, lage):
    wert = wahl[x.id]
    satz = o.stand(x.id, wert, wahl, lage)[1]
    statt = {wert: s for s in umstieg.saetze(lage, wahl) if x.id == 'controller'}
    if x.id == 'controller' and wahl['version'] != 'original' and umstieg.aelter(lage):
        statt = dict(dualsense=umstieg.NUR_DUALSENSE)
    r = x.regler
    # `rule`: gesperrt nur wegen der uebrigen Einstellung (z. B. 1440p mit Series S), nicht wegen dieses Macs
    return dict(id=x.id, title=x.titel, card=x.karte, text=x.text, value=wert, shown=o.zeigen(x.id, wert), badge=o.marke(x.id, wert, wahl, lage), remark=satz,
                applies=o.gilt(x.id, dict(wahl, log='on')),       # ob die Stufe zu sehen ist, entscheidet das Fenster ohne Wartezeit
                values=[dict(id=w.id, name=o.wertname(x.id, w, wahl), text=statt.get(w.id, w.text), blocked=o.sperre(x.id, w.id, wahl, lage), rule=bool(o.sperre(x.id, w.id, wahl)))
                        for w in zur_wahl(x, wahl, lage)],
                range=dict(low=r.von, high=r.bis, step=r.schritt) if r else None, **knoepfe(x, wahl, lage))


def vorher(name):
    """Was in earlier/ unter diesem Namen liegt (staende.NAME)"""
    was = {'': 'Before the session of', '-add': 'Before slots were added on', '-import': 'Copied save, replaced on', '-own': 'Your progress until'}[name[15:]]
    return was+time.strftime(' %d %b %Y, %H:%M', time.strptime(name[:15], '%Y%m%d-%H%M%S'))


def spielstaende(orte):
    if spiel.pruefen(orte.spiel_exe):
        return None
    s = Staende(orte)
    da = s.angebot()
    return dict(kind=s.quelle()[1], text=s.satz(), original=bool(s.original), earlier=[dict(id=n, label=vorher(n)) for n in s.liste()],
                offer=dict(path=da.pfad, port=da.port, label=datum(da.wann)) if da else None)


def gefundene(orte, ort=None):
    """Was "Import save…" zur Auswahl stellt: alles, was andere Ports auf diesem Mac haben, oder was in einer gewaehlten Datei oder einem Ordner steckt"""
    s = Staende(orte)
    return [dict(path=x.pfad, port=x.port, place=x.stelle, label=datum(x.wann), slots=[dict(name=p.titel or p.name, label=datum(p.wann)) for p in x.plaetze],
                 free=len(s.freie(x)), settings=len(x.alle) > len(x.plaetze), damaged=len(x.kaputt)) for x in s.andere(ort)]


def groessentext(wahl):
    (ab, ah), (ib, ih) = o.groesse(wahl)
    if (ib, ih) == (ab, ah):
        return 'Native: rendered and shown at %d × %d, nothing is scaled up' % (ab, ah)
    return 'Rendered at %s%d × %d, shown at %d × %d' % ('about ' if wahl['inner'] == 'game' and wahl['output'] == '1440p' else '', ib, ih, ab, ah)


def groessenhinweis(wahl):
    """Der Satz unter der inneren Groesse: welche es sind, und was sie kosten. Eine Zahl steht nur dort, wo es eine Fahrt gab."""
    bilder = o.probe(wahl)
    return '%s. %s' % (groessentext(wahl), 'On an M5 Pro that was about %d frames per second, standing still.' % bilder if bilder else
                       'More pixels show more and cost time.')


def aufbauen(lage, wunsch, updates=None, neu=None):
    """`wunsch` ist, was eingestellt wurde. Was dieser Mac davon kann, steht in `choice`, der Unterschied in `notes`. `neu`: das Update, das wartet."""
    wahl, saetze = o.angepasst(wunsch, lage)
    orte, g = lage.orte, lage.geraet
    fuer_original = wahl['version'] == 'original'
    # Fehlt etwas auf diesem Mac, steht der Grund meist schon neben der Option. Oben genuegt dann ein Satz fuer alle zusammen
    daneben = [x for x in o.OPTIONEN if wunsch[x.id] != wahl[x.id] and not o.sperre(x.id, wunsch[x.id], wahl) and o.sperre(x.id, wunsch[x.id], wahl, lage)]
    if daneben:
        def heisst(x):          # "60" oder "No limit" allein sagte niemandem etwas
            wert = o.zeigen(x.id, wunsch[x.id])
            return x.titel if wunsch[x.id] == 'on' else wert if x.id != 'frame_rate' else 'no frame limit' if wunsch[x.id] == 'max' else 'Frame rate '+wert
        saetze = ['Not everything you chose is possible here yet: %s. The reason is next to each.' % ', '.join(map(heisst, daneben))]+[
            s for s in saetze if not s.startswith(tuple(x.titel+': ' for x in daneben))]
    empfohlen, warum = profile.empfehlung(g, lage.notizen)
    if not fuer_original:
        saetze += umgebung.unterschiede(lage, umgebung.bauen(wahl, lage)[1]) if orte.da else [s for s in [lage.ungeprueft()] if s]
    grund = spiel.pruefen(orte.spiel_exe)
    fehlt = lage.start_fehlt(wahl)
    logs = [protokoll.angaben(p) for p in protokoll.alle(orte)]
    offen = [str(r) for r in protokoll.unsere_laeufe(orte) if (r/'fertig').exists()][:1]
    dieses, gesperrt, laeuft = profile.profil_von(wunsch), wache.gesperrt(orte), lauf.belegt(orte)

    def schild(p):
        if fuer_original:
            return False, 'Original uses its own settings'
        if not p['tested'] or o.stand('version', wahl['version'], wahl, lage)[0] != o.TESTED:
            return False, 'Estimate, not tested yet'
        hier = o.angepasst(dict(wunsch, **p['settings']), lage)[0]
        if any(hier[n] != p['settings'][n] for n in o.IM_PROFIL):
            return False, 'Parts missing, not tested'
        return (True, 'Tested') if o.stand('fsr4', hier['fsr4'], hier, lage)[0] == o.TESTED else (False, 'Not tested yet with the title notes from Setup')
    return dict(
        v=1, repo=str(REPO), mac=dict(line=lage.zeile(), missing=[dict(name=n, reason=s) for n, s in lage.fehlliste(wahl)]),
        setup=dict(done=orte.da, possible=(REPO/'tools/einrichten/einrichten.py').is_file(), hybrid=False, own=', '.join(orte.eigenes())),
        profile=dieses, recommended=empfohlen, recommendation=warum,
        profiles=[dict(id=k, name=p['name'], note=profile.notiz(k, lage.notizen), tested=schild(p)[0], label=schild(p)[1]) for k, p in profile.PROFILE.items()],
        game=dict(ok=not grund, reason=grund, folder=orte.spiel.name if orte.spiel else '', file=orte.exe_name),
        wish=wunsch, choice=wahl, notes=saetze, options=[option(x, wahl, lage) for x in o.OPTIONEN if o.gibt_es(x.id, lage.familie)],
        size='' if fuer_original else groessenhinweis(wahl), saves=None if fuer_original else spielstaende(orte),
        guard=dict(on=not fuer_original, text=original.OHNE_SCHUTZ if fuer_original else 'Hang protection: always on'),
        start=dict(ok=not fehlt, reason=fehlt), benchmark=benchmark.anzeige(lage, wunsch), blocked=gesperrt, running=laeuft,
        logs=dict(list=logs, bytes=sum(x['bytes'] for x in logs), unsaved=offen[0] if offen else ''), keys=tasten.anzeige(orte), updates=updates,
        popups=[] if gesperrt or laeuft else popups.alle(lage, wunsch, neu))
