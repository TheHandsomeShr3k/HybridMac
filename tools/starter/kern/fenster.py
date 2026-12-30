# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Alles, was das Fenster zeigt, als ein JSON-Objekt. Die App rechnet nichts selbst, darum sagen App und Terminal dasselbe."""
import os
import time

from . import benchmark, bildformat, controller, f10, lagen, lauf, optionen as o, original, popups, profile, protokoll, spiel, tasten, umgebung, umstieg, wache
from .lage import RAM_X, REPO
from .staende import Staende, datum


def zur_wahl(x, wahl, lage, wunsch):
    """Das Original steht nur da, wenn es hier eingerichtet wurde (oder noch gewaehlt ist, dann grau und mit dem Grund). Von den Bildformaten nur, was das Programm kann, und 21:9 nur
    mit einem breiten Schirm. Auch dort bleibt stehen, was noch gewaehlt ist."""
    if x.id == 'aspect':
        return [w for w in x.werte if w.id in bildformat.angebot(os.environ, lage.bildformate()) or w.id == wunsch['aspect']]
    return [w for w in x.werte if w.id != 'original' or wahl['version'] == 'original' or original.stand(lage.orte)]


def knoepfe(x, wahl, lage):
    """Was das Fenster unter einer Option anbietet, die nicht geht. `get`: holt FSR 4 und AMD Redstone von ihren Urhebern, der Titel des Knopfes oder None.
    `buttons`: holt, was zu FSR 4 fehlt, von diesem Mac [{title, folder}]. `instead`: stellt eine andere
    Option um, so wie ein Klick auf sie {title, option, value}. Das braucht zur Zeit keine: Series S kann dieselben Groessen wie Series X. Alles getrennt, denn nach einem Update fragt noch das alte Fenster diesen Kern, und fuer das holt jeder Knopf in `buttons` FSR 4."""
    return dict(get=lage.amd_knopf(x.id, wahl), buttons=lage.fsr4_wege(wahl) if x.id == 'fsr4' else [], instead=None)


def option(x, wahl, lage, wunsch=None):
    wert = wahl[x.id]
    satz, text = o.stand(x.id, wert, wahl, lage)[1], o.text(x, wahl)
    if x.id == 'frame_generation' and lage.redstone_empfohlen(wahl):
        text += ' Recommended for your %s: %s.' % (popups.heisst(lage), o.zeigen(x.id, 'redstone'))
    if (x.id, wert) == ('frame_generation', 'redstone') and lage.fuer_redstone and lage.bietet('frame_multiplier', wahl) and o.vielfaches(wahl) == 2:
        text += ' The menu also has 3× and 4×.'          # sonst sucht sie dort niemand. Vor dem M5 raet der Text von mehr ab, und fuer beides ist in einem kleinen Fenster kein Platz
    statt = {wert: umstieg.LOG_AN if x.id == 'log' else s for s in [umstieg.satz(lage, wahl, x.id)] if s}      # beim Log steht der Schalter schon daneben
    if x.id == 'controller' and wahl['version'] != 'original' and umstieg.aelter(lage):
        statt = dict(dualsense=umstieg.NUR_DUALSENSE)
    if x.id == 'aspect':
        statt = {w.id: bildformat.hinweis(w.id, os.environ) for w in x.werte}
    aus_f10 = f10.neben(lage.orte, x.id, x.id != 'fsr4' or not o.sperre('fsr4', 'on', wahl, lage)) if wahl['version'] != 'original' else ''
    knapp = speicherhinweis(wahl, lage, 'output') if x.id == 'output' else ''
    if aus_f10 or knapp:
        statt = {wert: ' '.join(filter(None, (aus_f10, knapp)))}
    r, proben = x.regler, umgebung.karte(umgebung.familie(lage)).get('WINMAC_ANISOTROPY')
    name = lambda w: o.wertname(x.id, w, wahl)+(', %s×' % proben if (x.id, w.id) == ('texture_filter', 'auto') and proben else '')      # so viele sind es auf diesem Chip
    # `rule`: gesperrt nur wegen der uebrigen Einstellung (z. B. eine innere Groesse ueber der Ausgabe), nicht wegen dieses Macs
    return dict(id=x.id, title=x.titel, card=x.karte, text=text, value=wert, shown=o.zeigen(x.id, wert, wahl), badge=o.marke(x.id, wert, wahl, lage), remark=satz,
                applies=o.gilt(x.id, dict(wahl, log='on')),       # ob die Stufe zu sehen ist, entscheidet das Fenster ohne Wartezeit
                values=[dict(id=w.id, name=name(w), text=statt.get(w.id, o.werttext(x.id, w, wahl)), blocked=o.sperre(x.id, w.id, wahl, lage), rule=bool(o.sperre(x.id, w.id, wahl)))
                        for w in zur_wahl(x, wahl, lage, wunsch or wahl)],
                range=dict(low=r.von, high=r.bis, step=r.schritt, times=r.mal) if r else None, **knoepfe(x, wahl, lage))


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
    ueber = o.skaliert_auf(wahl)
    return 'Rendered at %s%d × %d, %sshown at %d × %d' % ('about ' if wahl['inner'] == 'game' and any(n % 3 for n in (ab, ah)) else '', ib, ih,
                                                          'made %d × %d first, ' % o.ausgabe(wahl, ueber) if ueber != wahl['output'] else '', ab, ah)


def speicherhinweis(wahl, lage, name):
    """Ein Satz an der Zeile, die den Speicher eines kleinen Macs eng macht (lage.knapp), sonst ''. Beim Bildformat steht er bei den Groessen, mit allem anderen, was es kostet"""
    gb = lage.knapp(wahl)
    if not gb or name != o.holt_mehr(wahl):
        return ''
    return ('It takes more memory than 16:9. Your %d GB can run out.' if name == 'aspect' else         # kurz: Mehr als zwei Zeilen haben auf der Seite keinen Platz
            'Takes about 1.3 GB more memory than 1080p rendered at 1280 × 720. This Mac has %d GB, and it can run out.') % gb


def groessenhinweis(wahl, lage):
    """Der Satz unter der inneren Groesse: welche es sind, und was sie kosten. Eine Zahl steht nur dort, wo es eine Fahrt gab."""
    bilder, mehr, (b, h) = o.probe(wahl), o.mehr_pixel(wahl), o.groesse(wahl)[1]
    knapp = speicherhinweis(wahl, lage, 'inner') or speicherhinweis(wahl, lage, 'aspect')
    if knapp:
        return '%s. %s' % (groessentext(wahl), knapp)
    (kb, kh) = kleinstes = o.kleinstes(wahl)
    if (b, h) < kleinstes:
        weniger = 100-round(100*b*h/(kb*kh))
        return '%s. Softer, with %d %% fewer pixels than %d × %d. Faster only where the graphics chip is what holds the game back.' % (groessentext(wahl), weniger, kb, kh)
    return '%s. %s' % (groessentext(wahl), 'On an M5 Pro that was about %d frames per second, standing still.' % bilder if bilder else
                       '%d %% more pixels than 16:9, and they cost time.' % mehr if mehr > 0 else 'More pixels show more and cost time.')


def aufbauen(lage, wunsch, updates=None, neu=None):
    """`wunsch` ist, was eingestellt wurde. Was dieser Mac davon kann, steht in `choice`, der Unterschied in `notes`. `neu`: das Update, das wartet."""
    wahl, saetze = o.angepasst(wunsch, lage)
    orte, g = lage.orte, lage.geraet
    fuer_original = wahl['version'] == 'original'
    # Fehlt etwas auf diesem Mac, steht der Grund meist schon neben der Option. Oben genuegt dann ein Satz fuer alle zusammen. Was hier gar nicht zu sehen ist, sagt seinen Grund weiter selbst
    daneben = [x for x in o.OPTIONEN if lage.bietet(x.id, wunsch) and wunsch[x.id] != wahl[x.id] and not o.sperre(x.id, wunsch[x.id], wahl) and o.sperre(x.id, wunsch[x.id], wahl, lage)]
    if daneben:
        def heisst(x):          # "60" oder "No limit" allein sagte niemandem etwas
            wert = o.zeigen(x.id, wunsch[x.id], wunsch)
            if x.id == 'frame_generation' and wunsch[x.id] != 'on':
                return '%s (%s)' % (x.titel, wert)
            return x.titel if wunsch[x.id] == 'on' else wert if x.id != 'frame_rate' else 'no frame limit' if wunsch[x.id] == 'max' else 'Frame rate '+wert
        saetze = ['Not everything you chose is possible here yet: %s. The reason is next to each.' % ', '.join(map(heisst, daneben))]+[
            s for s in saetze if not s.startswith(tuple(x.titel+': ' for x in daneben))]
    empfohlen, warum = profile.fuer(lage, wahl)
    if not fuer_original:
        saetze += umgebung.unterschiede(lage, umgebung.bauen(wahl, lage)[1]) if orte.da else [s for s in [lage.ungeprueft()] if s]
    grund = spiel.pruefen(orte.spiel_exe)
    fehlt = lage.start_fehlt(wahl)
    logs = protokoll.lesbare(orte)
    offen = [str(r) for r in protokoll.unsere_laeufe(orte) if (r/'fertig').exists()][:1]
    dieses, gesperrt, laeuft = profile.profil_von(wunsch), wache.gesperrt(orte), lauf.belegt(orte)

    def schild(p):
        if fuer_original:
            return False, 'Original uses its own settings'
        if not o.normal(wahl):
            return False, 'Not tested yet with %s' % o.format_von(wahl).name
        if not p['tested'] or o.stand('version', wahl['version'], wahl, lage)[0] != o.TESTED:
            return False, 'Estimate, not tested yet'
        hier = o.angepasst(dict(wunsch, **p['settings']), lage)[0]
        if any(hier[n] != p['settings'][n] for n in o.IM_PROFIL):
            return False, 'Parts missing, not tested'
        return (True, 'Tested') if o.stand('fsr4', hier['fsr4'], hier, lage)[0] == o.TESTED else (False, 'Not tested yet with the title notes from Setup')
    saetze = [s for s in (umstieg.satz(lage, wahl, n) for n in ('log', 'frame_generation', 'hdr')) if s]+saetze       # bei der Option auch, aber auf einer anderen Seite
    return dict(
        v=1, repo=str(REPO), mac=dict(line=lage.zeile(), missing=[dict(name=n, reason=s) for n, s in lage.fehlliste(wahl)],
                                      hanglog='' if fuer_original else ' '.join(x for x in (umgebung.hanglog_text(lage), umgebung.speedlog_text(lage)) if x)),
        setup=dict(done=orte.da, possible=(REPO/'tools/einrichten/einrichten.py').is_file(), hybrid=False, own=', '.join(orte.eigenes()), amd=lage.amd_setup(wahl)),
        profile=dieses, recommended=empfohlen, recommendation=warum,
        profiles=[dict(id=k, name=p['name'], note=profile.notiz(k, lage.notizen), tested=schild(p)[0], label=schild(p)[1]) for k, p in profile.PROFILE.items()],
        game=dict(ok=not grund, reason=grund, folder=orte.spiel.name if orte.spiel else '', file=orte.exe_name),
        wish=wunsch, choice=wahl, notes=saetze, options=[option(x, wahl, lage, wunsch) for x in o.OPTIONEN if lage.bietet(x.id, wunsch)],
        size='' if fuer_original else groessenhinweis(wahl, lage), saves=None if fuer_original else spielstaende(orte),
        guard=dict(on=not fuer_original, text=original.OHNE_SCHUTZ if fuer_original else 'Hang protection: always on'),
        start=dict(ok=not fehlt, reason=fehlt), benchmark=benchmark.anzeige(lage, wunsch), blocked=gesperrt, running=laeuft,
        logs=dict(list=logs, bytes=sum(x['bytes'] for x in logs), unsaved=offen[0] if offen else '', lost=not laeuft and protokoll.abgerissen(orte)), keys=tasten.anzeige(orte, tasten.gesperrt(lage, wahl), tasten.einblendungen(lage)),
        controller=lagen.dazu(orte, controller.anzeige(lage, wahl), tasten.einblendungen(lage)), updates=updates,
        popups=[] if gesperrt or laeuft else popups.alle(lage, wunsch, neu))
