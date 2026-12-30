#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""HybridMac from the Terminal. The app (tools/starter/app) calls exactly this file, so both can do the same.
Runs with Apple's own Python (/usr/bin/python3, 3.9 or newer), without extra packages.

  starter.py show                      this Mac, your settings, what works here and what is untested
  starter.py check   [options]         check everything and show what would be started. Starts nothing
  starter.py start   [options]         start the game. After an update that needs new shaders it says so and ends with code 79, until "shaders all" has made them.
                                       --skip-native starts it all the same, to look for an error or for a test. The game then makes them while you play, and that can stutter
                                       --set NAME=VALUE sets one switch of the game for this one time, also with check and show, and more than once (docs/tuning.md)
  starter.py game    [PATH TO .exe]    show or choose your copy of the game
  starter.py keys    [names]           which key does what, and what the keys are called here
  starter.py keys    set ACTION [KEY ...]|reset [ACTION]       put an action on other keys (no KEY: on none), or take that back
  starter.py controller [show KIND]    what each button of your controller does, for dualsense, dualshock4, xbox, nintendo or other
  starter.py controller set KIND.BUTTON NAME|reset [KIND]      let a button do something else (dualsense.R1 RT, with foot. or car. before the button only there), or take that
                                       back. Also rumble and trigger (on, off), vibration, buzz, resist.left, resist.right (0 to 100), light (auto, off, #0040FF), dead.left,
                                       dead.right, swap, invert
  starter.py shaders status|all|warm   shaders for exactly this graphics chip: progress, prepare all, only prewarm
  starter.py saves   list|original|restore ID|take      which save the next start uses, and which ones other ports on this Mac have
  starter.py saves   take [FILE OR FOLDER] [--play|--add]      copy a save from somewhere else; --play starts from it at once, --add only adds its slots
  starter.py logs    list|show|pack|note|share|report|rescue|upload|delete      share: a message to HybridMac about a log, filled in. Only you can send it
                                       rescue: the log and the progress of a session that was cut off, for example because the Mac went off. The next start does that too
  starter.py update  status|check|auto|install|switch|versions|back|original
  starter.py private [FOLDER]          take over the private folder of another Mac, or say what yours has
  starter.py amd                       get FSR 4 and AMD Redstone from their makers, as far as they are missing; asks first
  starter.py fsr4 [FOLDER]             take over the FSR 4 runtime of a WinMac on this Mac, or of the folder you name, and build it in
  starter.py setup   [options]         build what is missing here, for example the Hybrid. Asks once, before it downloads anything
  starter.py alias                     no longer changes anything, and says why (docs/tuning.md)
  starter.py trial   [NAME|off]        for a test when the graphics chip drops out now and then: one thing different, until off (docs/tuning.md)
  starter.py hanglog [on|off]          for someone whose graphics chip hangs now and then: the session log says where it stopped (docs/tuning.md)
  starter.py speedlog [on|off]         for someone whose Mac is slower than it should be: the session log gets a table of what takes how long on the graphics chip
  starter.py env --json                only the switches of the game (for tools/shader-werkstatt)

Without options the last settings count. --profile NAME takes one of the profiles in profiles.json."""
import argparse
import json
import os
import re
import signal
import subprocess as sp
import sys
from pathlib import Path

HIER = Path(__file__).resolve().parent
sys.path.insert(0, str(HIER))
from kern import f10, gesetzt, karte_voll, optionen as o, passt, popups, profile, spiel, umgebung, umstieg     # noqa: E402
from kern.lage import Lage                                    # noqa: E402
from kern.orte import Orte                                    # noqa: E402

UPDATE, EINRICHTEN = HIER.parent/'update/update.py', HIER.parent/'einrichten/einrichten.py'


def sagen(*text):
    print(*text, flush=True)


def json_zeile(wert):
    sagen(json.dumps(wert, ensure_ascii=False, separators=(',', ':')))


def erste_wahl(lage):
    """Solange nichts gespeichert ist: das Profil, das zu diesem Mac passt, und AMD Redstone, wo wir es empfehlen und es damit geht."""
    wunsch = profile.anwenden(profile.fuer(lage)[0], dict(o.STANDARD, aspect=popups.gewaehltes_format(lage.orte)))
    wunsch.update(f10.tempo(lage.orte))
    return dict(wunsch, frame_generation='redstone') if lage.redstone_empfohlen(o.angepasst(wunsch, lage)[0]) else wunsch


def auswahl_lesen(lage, klar=()):
    """Die zuletzt gewünschte Einstellung, beim ersten Mal die erste Wahl. `klar`: was jemand gerade selbst verlangt. Was dieser Mac gar nicht zeigt, zählt
    nicht: Die Datei kann von einem anderen kommen."""
    lage.log_gewaehlt, lage.bilder_gewaehlt, lage.hdr_gewaehlt, lage.format_gewaehlt = (n in klar for n in ('log', 'frame_generation', 'hdr', 'aspect'))
    try:
        gemerkt = dict(dict(f10.tempo(lage.orte), aspect=popups.gewaehltes_format(lage.orte)), **o.gemerkt(json.loads((lage.orte.ordner/'auswahl.json').read_text(encoding='utf-8'))))
        wunsch = o.fertig({n: w for n, w in gemerkt.items() if o.gibt_es(n, lage.familie)})
    except (OSError, ValueError, TypeError, AttributeError):
        return erste_wahl(lage)
    return umstieg.gelesen(lage, wunsch, klar)


def auswahl_merken(lage, wunsch):
    """Gibt zurück, was jetzt gespeichert ist: Lässt sich ein Umstieg (umstieg.py) nicht festhalten, ist es weiter der alte Wert."""
    ordner = lage.orte.ordner
    ordner.mkdir(parents=True, exist_ok=True)
    tmp = ordner/('auswahl.json.%d' % os.getpid())
    schreiben = lambda w: tmp.write_text(json.dumps(w, ensure_ascii=False, indent=1), encoding='utf-8')
    schreiben(wunsch)           # zuerst: Ist die Platte voll, bricht es hier ab, und der Merker bleibt weg
    vorher, wunsch = wunsch, umstieg.festhalten(lage, wunsch)
    if wunsch != vorher:
        schreiben(wunsch)
    os.replace(tmp, ordner/'auswahl.json')
    f10.abgleichen(lage.orte, wunsch)
    if wunsch['m5_shaders'] == 'on':
        popups.gefragt(lage.orte).touch()
    if wunsch['frame_generation'] == 'redstone':
        popups.redstone_gezeigt(lage.orte).touch()
    if o.vielfaches(wunsch) > 2:
        popups.mehr_gezeigt(lage.orte).touch()
    if lage.format_gewaehlt or popups.gewaehltes_format(lage.orte) != wunsch['aspect']:         # auch wenn ein anderes Fenster es umstellt (karte_voll.leichter)
        umstieg.steht(popups.format_gefragt(lage.orte), wunsch['aspect'])
    return wunsch


def wuenschen(args, lage, grund=None):
    """(Wunsch, Wahl, Sätze). Der Wunsch wird gemerkt, die Wahl ist der Wunsch ohne das, was hier gerade nicht geht.
    Was jemand ausdrücklich verlangt und was nicht geht, ist ein Fehler und wird nicht still geändert."""
    klar = {n: getattr(args, n) for n in o.NACH_ID if getattr(args, n, None) is not None}
    wunsch = dict(grund or auswahl_lesen(lage, klar))
    if args.profile:
        wunsch = profile.anwenden(args.profile, wunsch)
    vorher = dict(wunsch)
    for name, wert in klar.items():
        wunsch[name] = o.wert_lesen(name, wert)
    wunsch = o.mitziehen(wunsch, klar, lage, vorher)
    wahl, saetze = o.angepasst(wunsch, lage)
    streit = [o.sperre(n, wunsch[n], dict(wahl, **{n: wunsch[n]}), lage) or 'It does not fit the other settings.'
              for n in klar if wahl[n] != wunsch[n]]
    if streit:
        raise ValueError(' '.join(dict.fromkeys(streit)))
    return wunsch, wahl, umstieg.saetze(lage, wunsch)+saetze


def kopf(lage, wunsch, wahl):
    from kern import fenster
    sagen(lage.zeile())
    if wahl['version'] == 'original':
        sagen('Original WinMac, it uses its own settings')
    else:
        sagen('Profile %s%s · %s' % (profile.name(profile.profil_von(wunsch)), '' if all(wunsch[n] == wahl[n] for n in o.IM_PROFIL) else
                                     ' (not everything in it works here, see below)', fenster.groessentext(wahl)))


def tabelle(wahl, lage):
    for x in (x for x in o.OPTIONEN if o.gilt(x.id, wahl) and lage.bietet(x.id, wahl)):
        wort = o.marke(x.id, wahl[x.id], wahl, lage)
        grau = {}
        for w in x.werte:
            if x.id == 'aspect' and w.id not in (o.NORMAL, *lage.bildformate()):         # kann das Programm nur eines davon, gibt es das andere hier nicht
                continue
            grund = o.sperre(x.id, w.id, wahl, lage)
            if grund and w.id != wahl[x.id]:
                grau.setdefault(grund, []).append(o.zeigen(x.id, w.id, wahl))
        sagen('  %-20s %-24s %s' % (x.titel, o.zeigen(x.id, wahl[x.id], wahl), wort))
        for grund, namen in grau.items():
            sagen('  %-20s   not here · %s: %s' % ('', ', '.join(namen), grund))
    sagen('  %-20s %-24s' % ('Hang protection', 'not in Original' if wahl['version'] == 'original' else 'always on'))


def zeigen(args):
    lage = Lage.lesen(args.pfade, frisch=True)
    wunsch, wahl, saetze = wuenschen(args, lage)
    saetze = saetze+[x for x in [gesetzt.satz(gesetzt.lesen(args.set, lage, wahl))] if x]
    kopf(lage, wunsch, wahl)
    sagen(profile.fuer(lage, wahl)[1]+'\n')
    tabelle(wahl, lage)
    for satz in saetze+[x for x in [wahl['version'] != 'original' and f10.satz(lage.orte), lage.ungeprueft(), lage.start_fehlt(wahl)] if x]:
        sagen('\n'+satz)
    return 0


def pruefen(args):
    """Alles, was vor einem Start geprüft wird, ohne zu starten und ohne etwas anzulegen."""
    from kern import lauf, original
    lage = Lage.lesen(args.pfade, frisch=True)
    wunsch, wahl, saetze = wuenschen(args, lage)
    von_hand = gesetzt.lesen(args.set, lage, wahl)
    saetze = saetze+[x for x in [gesetzt.satz(von_hand)] if x]
    lauf.stille()
    fehlt = lage.start_fehlt(wahl)
    if wahl['version'] == 'original':
        e, angaben, befehl = ({}, {}, []) if fehlt else (original.umgebung(lage.orte, wahl), {}, original.befehl(lage.orte))
    else:
        e, angaben = umgebung.bauen(wahl, lage, lage.orte.laeufe/'SESSION', von_hand)
        befehl = [] if fehlt else umgebung.befehl(wahl, lage.orte, angaben['konsole'])
    if not fehlt:
        fehlt = lauf.erst_native(lage, wahl)[0]
        lauf.vorbedingungen(lage, wahl)
    if args.json:
        json_zeile(dict(choice=wahl, notes=saetze, details=angaben, env=e, missing=fehlt, command=befehl))
        return 1 if fehlt else 0
    kopf(lage, wunsch, wahl)
    if lage.orte.eigenes():
        sagen('Private folder found: '+', '.join(lage.orte.eigenes()))
    sagen()
    tabelle(wahl, lage)
    for satz in saetze+(umgebung.unterschiede(lage, angaben)+[s for s in (umgebung.hanglog_text(lage), umgebung.speedlog_text(lage)) if s] if angaben else []):
        sagen('\n'+satz)
    if args.env:
        sagen()
        for k in sorted(e):
            sagen('%s=%s' % (k, e[k] if len(e[k]) < 160 else e[k][:120]+' … (%d characters)' % len(e[k])))
    if fehlt:
        sagen('\nThe game cannot start like this yet. '+fehlt)
        return 1
    sagen('\nCommand:\n  '+' '.join(befehl))
    sagen('\nAll good. Nothing was started.')
    return 0


def starten(args):
    from kern import benchmark, lauf, wache
    lage = Lage.lesen(args.pfade, frisch=True)
    if not args.benchmark:
        wunsch, wahl, _ = wuenschen(args, lage)
        von_hand = gesetzt.lesen(args.set, lage, wahl)       # vor dem Merken: Steht dort ein Fehler, bleibt alles, wie es war
        wunsch = auswahl_merken(lage, wunsch)
        wache.FUER_APP = args.for_app
        for satz in umstieg.saetze(lage, wunsch):       # gleich hier: Gespeichert ist der Umstieg schon, aber der Start kann noch scheitern
            wache.sagen(satz, 'note')
        return lauf.starten(lage, *o.angepasst(wunsch, lage), melden=args.for_app, ohne_native=args.skip_native, gesetzt=von_hand, gewarnt=args.warned)
    if args.set:
        raise ValueError('The benchmark runs with the same switches on every Mac, so --set does not go with it.')
    if args.profile or args.version == 'original' or any(getattr(args, n, None) is not None for n in o.NACH_ID if n not in benchmark.FREI):
        raise ValueError('The benchmark always uses its own settings. Only --controller can be added.')
    _, wahl, saetze = wuenschen(args, lage, grund=benchmark.wunsch(args.benchmark, auswahl_lesen(lage)))      # nichts davon wird gemerkt
    saetze = [s for s in saetze if s != umstieg.SATZ_LOG]       # hier läuft es immer mit
    s = {} if args.for_app else benchmark.werkstatt.stand(lage.orte)
    if s and (args.skip_native or not s['must']):       # im Fenster steht beides vor dem Start. Und braucht es erst "Make native", sagt lauf.starten gleich das
        if sys.stdin.isatty():
            sagen('Benchmark, %s\n' % benchmark.ART[args.benchmark])
            for i, satz in enumerate(benchmark.schritte(app=False), 1):
                sagen('  %d. %s' % (i, satz))
        if wahl['prewarmed'] != 'on' or benchmark.ohne_shader(s):
            sagen('\n'+benchmark.OHNE_SHADER % './Start.command shaders all')
        if sys.stdin.isatty():
            input('\nPress Enter to start, Ctrl+C to leave. ')
    return lauf.starten(lage, wahl, saetze, melden=args.for_app, bench=args.benchmark, ohne_native=args.skip_native)


def umgebung_zeigen(args):
    """Für andere Werkzeuge: genau die Schalter, mit denen das Spiel hier startet. Grundlage ist das Profil "Standard", nicht die
    letzte Wahl, damit das Ergebnis immer gleich ist. Nur "M3/M4 Experimental Shader Speedup" kommt aus der letzten Wahl, denn davon hängt
    fast jeder Shader ab. Was dieser Mac nicht kann, ist schon heraus: Dafür soll die Werkstatt auch keine Shader vorbereiten. Das Session log ist hier
    aus wie immer: Es ändert keinen Shader, und so bekommt die Werkstatt dieselben Schalter wie vorher."""
    lage = Lage.lesen(args.pfade)
    grund = dict(o.STANDARD, log='off', m5_shaders=auswahl_lesen(lage)['m5_shaders'])
    e = umgebung.bauen(wuenschen(args, lage, grund=grund)[1], lage)[0]
    if args.json:
        json_zeile(e)
    else:
        for k in sorted(e):
            sagen('%s=%s' % (k, e[k]))
    return 0


def lage_zeigen(args):
    """Alles, was die App auf einen Blick braucht, als eine JSON-Zeile. Mit --popup hat jemand auf eines der Fenster aus kern/popups.py geantwortet."""
    from kern import fenster, lauf, tasten, wechsel
    sys.path.insert(0, str(UPDATE.parent))
    import update
    lage, knopf = Lage.lesen(args.pfade), popups.stellt_ein(args.popup, args.button)
    klar = dict(json.loads(args.choice or '{}'), **knopf)
    bisher = auswahl_lesen(lage) if knopf and args.popup.startswith(popups.BESSER) else None
    vorher = auswahl_lesen(lage, klar)
    if (args.popup or '').startswith(karte_voll.VOLL):
        karte_voll.merken(lage.orte, args.popup)
        if args.button == 'use':
            knopf = karte_voll.leichter(o.angepasst(vorher, lage)[0])
            klar.update(knopf)
    wunsch = o.mitziehen(o.fertig(klar, vorher), klar, lage, vorher)
    if bisher:
        wunsch = popups.bilder_bleiben(lage, bisher, wunsch)
    if args.profile:
        wunsch = profile.anwenden(args.profile, wunsch)
    neu = args.popup == popups.BILDWAHL and not (lage.orte.ordner/'auswahl.json').exists()          # dann merkt sich nur das Fenster das Format (popups.gewaehltes_format)
    if knopf and not neu or args.save and (args.choice or args.profile):
        wunsch = auswahl_merken(lage, wunsch)
        popups.selbst_gewaehlt(lage, vorher, wunsch)
        if klar.get('controller') == 'keyboard':        # im Fenster ausgewaehlt: Es zeigt die Tasten in diesem Augenblick. Ein Profilwechsel zeigt nichts
            tasten.gezeigt(lage.orte).touch()
    # Laesst sich eine Antwort nicht merken (Platte voll, Ordner nur lesbar), kommt das Fenster beim naechsten Oeffnen noch einmal, und mehr geschieht nicht
    if args.popup == 'm5_shaders':
        umstieg.steht(popups.gefragt(lage.orte))
    if args.popup == 'redstone':        # bei beiden Knoepfen: Danach steht er noch unter der Option
        umstieg.steht(popups.redstone_gezeigt(lage.orte))
        if profile.mit_fsr4(lage)[0]:
            popups.bessere_merken(lage.orte, popups.BESSER_FSR4)        # auch dieses bot FSR 4 an
    if (args.popup or '').startswith(popups.STATT):
        popups.dazu_merken(popups.statt_gesagt(lage.orte), args.popup)
        umstieg.steht(popups.redstone_gezeigt(lage.orte))          # wer es gewaehlt hat, kennt es
    if args.popup:
        popups.heute_merken(lage.orte, args.popup)
    if neu and knopf:
        popups.format_gefragt(lage.orte).write_text(knopf['aspect'], encoding='utf-8')          # eine Wahl, die sich nicht merken laesst, ist ein Fehler, genau wie in auswahl_merken
    elif args.popup == popups.BILDWAHL and not knopf:       # auch wer es wegklickt: Dann bleibt 16:9, und niemand fragt noch einmal
        umstieg.steht(popups.format_gefragt(lage.orte))
    if (args.popup or '').startswith(popups.NATIVE):        # auch hier: Solange es Pflicht ist, steht es danach beim grossen Knopf
        popups.native_merken(lage.orte, args.popup)
    if (args.popup or '').startswith(popups.BESSER):
        popups.bessere_merken(lage.orte, args.popup)
    if (args.popup or '').startswith((popups.LANG, popups.CRASH)):
        popups.karte_merken(lage.orte, args.popup, args.button == popups.NIE)
    if args.popup == popups.MEHR:
        umstieg.steht(popups.mehr_gezeigt(lage.orte))
    if args.popup == popups.AUSSETZER:
        popups.ohne_strahlen_merken(lage.orte)
    lauf.aufraeumen(lage.orte)          # Logs, deren 72 Stunden um sind
    if args.popup == 'update':          # auch bei "Update now": Bricht es ab, soll das Fenster nicht gleich wieder dastehen
        update.spaeter(lage.orte)
    if args.popup in (popups.NEU, popups.ALT) or wechsel.erledigt(lage.orte) or wechsel.gewechselt(lage.orte) and update.verlassen(lage.orte):      # was "Go back" macht, sagte schon das Fenster davor
        wechsel.gelesen(lage.orte)
    verlor = tasten_stellen(lage, o.angepasst(wunsch, lage)[0], args.key, args.keys_reset)
    for x in args.f10 or ():
        f10.waehlen(lage.orte, *x.partition('=')[::2])
    controller_stellen(lage, o.angepasst(wunsch, lage)[0], args.pad, args.pad_reset)
    z, wer = fenster.aufbauen(lage, wunsch, update.stand(lage.orte), update.wartet(lage.orte)), wechsel.steht_an(lage.orte)
    z['keys']['change']['told'] = verlor
    gleich = bool(wer) and not wechsel.dauert(lage.orte)
    if gleich:          # Ein altes Fenster fragt, und das neue liegt schon da. Der Tausch wartet, bis nichts offen ist, und was es zu sagen gibt, sagt dann das neue
        z['popups'] = []
    elif not z['running'] and not z['blocked']:
        alt = wechsel.bleibt_alt(lage.orte, gleich)
        if alt == 'disk' and z['updates']['unfinished']:        # jemand hat das Update angehalten, bevor es gebaut war. "Update" macht das noch
            alt = ''
        z['popups'] = [popups.altes_fenster(alt)]*bool(alt)+[popups.neu_da(lage, update.gebracht(lage.orte), z['updates']['unfinished']) for _ in range(wechsel.gewechselt(lage.orte))]+z['popups']
    if args.popup:      # nicht gleich nach der Antwort auf ein anderes: Es kommt, wenn die App das naechste Mal fragt
        z['popups'] = [f for f in z['popups'] if not f['id'].startswith(popups.NACH_DEN_ANDEREN)]
    json_zeile(z)
    if wer:
        wechsel.anstossen(HIER/'starter.py', args.pfade, wer)
    return 0


def tasten_stellen(lage, wahl, neu, zurueck):
    """`neu`: ['HANDLUNG=TASTE,TASTE', ...], alles in einem Zug. `zurueck`: eine Handlung wie ab Werk, '' = alle, None = nichts davon. Zurück kommt der Satz, welche andere Handlung
    dabei eine Taste verlor."""
    from kern import tasten
    if not neu and zurueck is None:
        return ''
    grund = tasten.gesperrt(lage, wahl)
    if grund:
        raise ValueError(grund)
    if zurueck is not None:
        return tasten.zuruecksetzen(lage.orte, zurueck)
    return tasten.umstellen(lage.orte, {a: [t for t in w.split(',') if t] for a, _, w in (x.partition('=') for x in neu)})


def tasten_zeigen(args):
    from kern import tasten
    if args.what == 'names':
        sagen('Letters and signs are called after their place on an American keyboard, whatever yours says there.')
        sagen(', '.join(n for n in tasten.NAMEN if n not in tasten.FEST))
        return 0
    lage = Lage.lesen(args.pfade)
    wahl = o.angepasst(auswahl_lesen(lage), lage)[0]
    satz = tasten_stellen(lage, wahl, ['%s=%s' % (args.action or '', ','.join(args.keys))], None) if args.what == 'set' else tasten_stellen(lage, wahl, None, args.action or '') if args.what == 'reset' else ''
    blatt = tasten.anzeige(lage.orte, tasten.gesperrt(lage, wahl), tasten.einblendungen(lage))['change']
    for zeile in tasten.tabelle(tasten.lesen(lage.orte)[0]):
        sagen(zeile)
    sagen('\n'+(blatt['blocked'] or blatt['note']))
    if blatt['own']:
        sagen('With * you have changed it. ./Start.command keys reset takes everything back.')
    if satz:
        sagen(satz)
    return 0


def controller_stellen(lage, wahl, neu, zurueck):
    """`neu`: ['ART.SCHLUESSEL=WERT', ...], alles in einem Zug. `zurueck`: eine Art wie ab Werk, '' = alle, None = nichts davon."""
    from kern import controller
    if not neu and zurueck is None:
        return
    grund = controller.gesperrt(lage, wahl)
    if grund:
        raise ValueError(grund)
    controller.umstellen(lage.orte, neu or (), zurueck)


def controller_zeigen(args):
    from kern import controller
    lage = Lage.lesen(args.pfade)
    wahl = o.angepasst(auswahl_lesen(lage), lage)[0]
    art = (args.name or '').partition('.')[0]
    if args.what == 'set':
        if not args.name or args.value is None:
            raise ValueError('Say what: ./Start.command controller set dualsense.R1 RT')
        controller_stellen(lage, wahl, ['%s=%s' % (args.name, args.value)], None)
    elif args.what == 'reset' and '.' in (args.name or ''):         # nur dieser eine Knopf
        controller_stellen(lage, wahl, ['%s=%s' % (args.name, controller.ZURUECK)], None)
    elif args.what == 'reset':
        controller_stellen(lage, wahl, None, art)
    elif art and art not in controller.ARTEN:
        raise ValueError('There is no kind of controller "%s". It is %s.' % (art, ', '.join(controller.ARTEN)))
    stand, blatt = controller.lesen(lage.orte)[0], controller.anzeige(lage, wahl)
    for a in [art] if art else list(stand) or ['dualsense']:
        for zeile in controller.tabelle(stand, a):
            sagen(zeile)
        for wo, text in (('foot', 'on foot'), ('car', 'in a car')):
            weg = blatt['kinds'][a]['missing'][wo]
            if weg:
                sagen('  No button does this %s now: %s' % (text, ', '.join(blatt['actions'][w][wo] for w in weg)))
        sagen()
    sagen(blatt['blocked'] or blatt['note'])
    if stand:
        sagen('With * you have changed it. ./Start.command controller reset takes everything back.')
    return 0


def platz_zeigen(args):
    """Fragt die App beim Klick auf "Start game": Passt das Spiel noch in den Speicher? `popup`: das Fenster, das es sonst sagt (kern/passt.py), null = es passt. Mit --never will es niemand mehr sehen"""
    lage = Lage.lesen(args.pfade)
    if args.never:
        passt.nie_wieder(lage.orte)
    json_zeile(dict(popup=None if args.never else passt.fenster(lage, wuenschen(argparse.Namespace(profile=None), lage)[1])))
    return 0


def fenster_tauschen(args):
    """Ruft nur lage_zeigen auf, siehe kern/wechsel.py"""
    from kern import wechsel
    return 0 if wechsel.tauschen(Orte.lesen(args.pfade), args.pid, args.since) else 1


def eingerichtet(args):
    """Rückgabe 0, wenn dieser Mac eingerichtet ist. Danach fragt Start.command."""
    return 0 if Orte.lesen(args.pfade).da else 1


def spiel_waehlen(args):
    orte = Orte.lesen(args.pfade)
    if args.path:
        spiel.merken(orte.ordner/'pfade.json', args.path)
        orte = Orte.lesen(args.pfade)
    grund = spiel.pruefen(orte.spiel_exe)
    if args.json:
        json_zeile(dict(ok=not grund, reason=grund, folder=orte.spiel.name if orte.spiel else '', file=orte.exe_name))
    else:
        sagen(grund or 'Your copy of the game: %s. Everything needed is there.' % orte.spiel_exe)
    return 1 if grund else 0


def alias_sagen(args):
    """Bis 2026-12-28-3 stellte man damit WINMAC_M4_VIS_ALIAS selbst um (umgebung.alias_datei). Der Rat dazu steht noch im Netz: Wer ihm folgt, erfährt, warum es das nicht mehr gibt."""
    lage = Lage.lesen(args.pfade)
    e, versuch = umgebung.bauen(auswahl_lesen(lage), lage)[0], umgebung.versuch_gewaehlt(lage.orte)
    sagen('"alias" no longer changes anything. On M1 to M4 a value set by hand could turn off part of what HybridMac does against hangs of the graphics chip, and it stayed through every update.')
    sagen('The next start uses WINMAC_M4_VIS_ALIAS=%s, %s.' % (
        e['WINMAC_M4_VIS_ALIAS'], 'as "trial %s" sets it' % versuch if 'WINMAC_M4_VIS_ALIAS' in umgebung.versuch_schalter(versuch, lage) else 'the value for this Mac'))
    return 0


def umlegen(args, datei, text, aus):
    """`hanglog` und `speedlog`: gilt ab dem nächsten Start, auch aus dem Fenster, bis `off`."""
    lage = Lage.lesen(args.pfade)
    datei = datei(lage.orte)
    if args.value == 'on':
        datei.parent.mkdir(parents=True, exist_ok=True)
        datei.touch()
    elif args.value:
        datei.unlink(missing_ok=True)
    sagen(text(lage) or aus)
    if args.value:
        sagen('This counts from the next start of the game.')
    return 0


def hanglog(args):
    """Für jemanden, dessen Grafikkarte ab und zu stehen bleibt."""
    return umlegen(args, umgebung.hanglog_datei, umgebung.hanglog_text, 'The hang log is off. "./Start.command hanglog on" turns it on: if the graphics chip stops, the session '
                   'log then says where. It costs %s.' % umgebung.HANGLOG_KOSTET)


def speedlog(args):
    """Für jemanden, dessen Mac langsamer ist, als er sein sollte."""
    return umlegen(args, umgebung.speedlog_datei, umgebung.speedlog_text, 'The speed log is off. "./Start.command speedlog on" turns it on: the log file of the '
                   'benchmark, or of a session with "Session log" on, then gets a table of what takes how long on the graphics chip. It costs %s.' % umgebung.SPEEDLOG_KOSTET)


def versuch_waehlen(args):
    """Für jemanden, dessen Grafikkarte ab und zu aussetzt: gilt ab dem nächsten Start, auch aus dem Fenster, bis `off` oder bis zum nächsten Update."""
    if args.value == 'textures':        # so hiess es in 2026-12-28-5, und so steht es dort in den Neuigkeiten. Seitdem hat es jeder
        sagen('There is nothing to try any more: since version 2026-12-28-6 every Mac gets the sharper textures by itself. "./Start.command trial soft" takes them back.')
        return 0
    lage = Lage.lesen(args.pfade)
    datei = umgebung.versuch_datei(lage.orte)
    if args.value == 'off':
        datei.unlink(missing_ok=True)
    elif args.value:
        datei.parent.mkdir(parents=True, exist_ok=True)
        umgebung.versuch_merken(args.value, lage.orte)
    sagen(umgebung.versuch_satz(lage, umgebung.bauen(auswahl_lesen(lage), lage)[1]) or umgebung.versuch_beendet(lage.orte) or 'Nothing is on trial.'+(
        '' if umgebung.versuch_shader('', lage.orte) else ' The shaders are still the ones for a trial. Click "Make native" once more.'))
    if args.value:
        sagen('This counts from the next start of the game.')
        return 0
    sagen('\nIf the graphics chip drops out now and then, or a dark room suddenly turns bright red on an M5, you can try one of these until the next update. Nobody knows yet whether it helps.')
    for name, (schalter, was, kosten) in umgebung.VERSUCHE.items():
        wer = umgebung.NUR_FUER.get(name, ((), ''))[1]          # auch '': Dann ist er fuer jeden Chip, nur muss die Fassung es koennen
        dafuer = 'Nobody has measured what it costs' if kosten is None else kosten if kosten.startswith('On ') else 'On an M5 Pro it costs '+kosten
        sagen('  ./Start.command trial %-11s %s.%s %s. (%s)' % (name, was[0].upper()+was[1:], ' Only for %s.' % wer if wer else '', dafuer, umgebung.versuch_namen(schalter, ' ')))
    return 0


def shader(args):
    from kern import werkstatt
    orte = Orte.lesen(args.pfade)
    if args.what == 'status':
        z = werkstatt.stand(orte)
        if args.json:
            from kern import wechsel
            json_zeile(dict(z, popups=popups.native(orte, z) if z['must'] and not (wechsel.steht_an(orte) and not wechsel.dauert(orte, False)) else []))      # das alte Fenster ist gleich weg, das neue fragt
        else:
            sagen(z['text'] or '%d of %d ready for this graphics chip' % (z['ready'], z['total']))
            if z['why']:
                sagen(z['why'])
        return 0 if z['ok'] else 1
    return werkstatt.aufrufen(orte, args.what, args.json)


def staende(args):
    from kern import fenster, lauf, wache
    from kern.staende import Staende
    orte = Orte.lesen(args.pfade)
    grund = spiel.pruefen(orte.spiel_exe)
    if grund:
        raise ValueError(grund)
    s = Staende(orte)
    da = []
    if args.what == 'list':
        satz, da = s.satz(), fenster.gefundene(orte, args.id)
    else:
        wache.FUER_APP = args.json
        with lauf.allein(orte):
            # Ging der Mac beim Spielen aus, wird erst der Fortschritt gerettet. Sonst taete es der naechste Start und begaenne damit, statt mit dem, was jemand hier waehlt
            retten = lambda: lauf.nachholen(orte)
            if args.what == 'restore':
                satz = s.holen(args.id or '', retten)
            else:
                retten()
                satz = s.zuruecksetzen() if args.what == 'original' else s.dazu(args.id) if args.add else s.uebernehmen(args.id, args.play)
    if args.json:
        json_zeile(dict(fenster.spielstaende(orte), note=satz if args.what == 'take' else '', found=da))
        return 0
    sagen(satz)
    if args.what == 'take' and not args.add and s.quelle()[1] == 'session':
        sagen('To begin with the copied one:  ./Start.command saves original')
    for n in s.liste():
        sagen('  %-22s   %s' % (n, fenster.vorher(n)))
    if da:
        sagen('\nWhat you can take over, with  ./Start.command saves take "PLACE"')
    for x in da:                    # die Namen stehen vielleicht in einer Datei aus dem Netz: Steuerzeichen darin lenkten das Terminal
        sagen(re.sub(r'[\0-\t\x0b-\x1f\x7f-\x9f]', '?', '  %s, saved %s, %d slot%s: %s\n    %s' % (
            x['port'], x['label'], len(x['slots']), '' if len(x['slots']) == 1 else 's', ', '.join(p['name'] for p in x['slots']), x['path'])))
    return 0


def logs(args):
    from kern import bericht, protokoll
    orte = Orte.lesen(args.pfade)
    alle = protokoll.alle(orte)
    if args.what == 'can-upload':
        repo, grund = protokoll.eigenes_repo()
        json_zeile(dict(ok=bool(repo), repo=repo, reason=grund))
        return 0 if repo else 1
    if args.what == 'list':
        z = protokoll.lesbare(orte)
        if args.json:
            json_zeile(z)
        else:
            for x in z:
                sagen('%s   %5.1f MB   %s   %s' % (x['name'], x['bytes']/1e6, '%.1f FPS' % x['fps'] if x['fps'] else x['ended'], x['note']))
            sagen('%d logs, %.1f MB' % (len(z), sum(x['bytes'] for x in z)/1e6))
        return 0
    if args.what == 'rescue':
        from kern import lauf, wache
        wache.FUER_APP = args.json
        if not lauf.belegt(orte):           # sonst spielt gerade jemand, und dann gibt es nichts zu retten
            with lauf.allein(orte):
                lauf.nachholen(orte)
                lauf.aufraeumen(orte, drin=True)
        return 0
    if args.what == 'delete':
        if not args.yes and (not sys.stdin.isatty() or input('Delete %d logs for good? [y/N] ' % len(alle)).strip().lower() not in ('y', 'yes')):
            raise ValueError('Nothing was deleted. Say --yes to delete all logs for good.')
        from kern import lauf
        with lauf.allein(orte):         # nie unter einem laufenden Spiel weg, und was ein abgerissener Lauf noch hat, wird zuerst gerettet
            lauf.nachholen(orte)
            n = protokoll.loeschen(orte)
        json_zeile(dict(ok=True, bytes=n)) if args.json else sagen('%.1f MB deleted.' % (n/1e6))
        return 0
    if args.what == 'pack':
        offen = [r for r in protokoll.unsere_laeufe(orte) if (r/'fertig').exists() and (not args.path or str(r) == args.path)]
        if not offen:
            raise ValueError('There is no session left whose log could be saved.')
        z = protokoll.packen(offen[0], orte, args.text or '')
        from kern import lauf
        lauf.wegwerfen(orte, offen[0])
        lauf.aufraeumen(orte)
    else:
        # Nur Dateien aus dem eigenen Ordner, gleich wie der Pfad geschrieben ist
        p = next((x for x in alle if not args.path or x.name == Path(args.path).name), None)
        if p is None:
            raise ValueError('There is no such session log.')
        if args.what == 'report':
            z, frage = bericht.machen(p, orte, args.scene or '', args.text or ''), popups.lange_sitzung(orte)
            if frage and frage['log'] == p.name:        # wer diese Sitzung schon von sich aus teilt, wird nicht mehr danach gefragt
                popups.karte_merken(orte, frage['id'])
            json_zeile(z) if args.json else sagen('%s\nBoth links open a page in your browser, filled in with this text. Only you can send it there, and then everyone can read it.\n\n'
                                                  'To HybridMac%s:\n%s\n\nTo MetalWatch, which compares how fast such projects run (tick the two boxes at the end):\n%s' % (
                                                      z['text'], ' (please drag the log file into it: %s)' % p if z['attach'] else '', z['issue'], z['link']))
            return 0
        if args.what == 'share':
            z, frage = bericht.teilen(p, orte, args.text, args.copied), popups.absturz(orte)
            if frage and frage['log'] == p.name:        # wie oben: Wer es schon schickt, wird nicht mehr gefragt
                popups.karte_merken(orte, frage['id'])
            json_zeile(z) if args.json else sagen('%s\n\n%s\nThis link opens the message in your browser, filled in. Only you can send it, with your GitHub account, and then everyone can read it.\n'
                                                  'Drag this file into it: %s\n\n%s' % (z['title'], z['text'], p, z['issue']))
            return 0
        if args.what == 'upload':
            satz = protokoll.hochladen(p, orte)
            json_zeile(dict(ok=True, text=satz)) if args.json else sagen(satz)
            return 0
        z = protokoll.notiz_dazu(p, orte, args.text or '') if args.what == 'note' else protokoll.angaben(p)
    if args.json:
        json_zeile(z)
    else:
        sagen(z['summary']+'\n'+'\n'.join('  %-16s %9d bytes' % (d['name'], d['bytes']) for d in z['files'])+'\n\n'+z['path'])
    return 0


def aktualisieren(args):
    os.execv(sys.executable, [sys.executable, '-I', '-B', str(UPDATE), *(['--pfade', args.pfade] if args.pfade else []), *(args.rest or ['status'])])


def einrichten(args):
    """Die Arbeit macht tools/einrichten, mit denselben Fragen im Terminal und im Fenster"""
    worte = [args.tun, *([args.path] if args.path else []), *(['--again'] if getattr(args, 'again', False) else []), *(['--json'] if args.json else [])] if args.tun in (
        'private', 'fsr4', 'amd') else ['run', *args.rest]
    os.execve(sys.executable, [sys.executable, '-I', '-B', '-u', str(EINRICHTEN), *worte],
              dict(os.environ, **({'WINMAC_HYBRID_PFADE': str(Path(args.pfade).absolute())} if args.pfade else {})))


def in_hilfe(x):
    """Das Bildformat nennt die Hilfe erst, wenn das Programm auf diesem Mac es kann. Ohne eines, oder wenn pfade.json nicht zu lesen ist, sagt sie davon nichts."""
    try:
        return x.id != 'aspect' or bool(Orte.lesen().hybrid.bildformate([w.id for w in x.werte if w.id != o.NORMAL]))
    except (OSError, ValueError):
        return False


def parser(hilfe=False):
    """`hilfe`: Jemand liest sie gleich. Nur dann lohnt der Blick in das Programm (in_hilfe)"""
    p = argparse.ArgumentParser(prog='starter.py', description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('--pfade', metavar='FILE', help='another pfade.json (otherwise ~/Library/Application Support/WinMac-Hybrid)')
    u = p.add_subparsers(dest='tun', metavar='COMMAND')
    wahl = argparse.ArgumentParser(add_help=False)
    wahl.add_argument('--profile', type=profile.heutige, choices=list(profile.PROFILE), help='; '.join('%s = %s' % (k, v['name']) for k, v in profile.PROFILE.items()))
    for x in o.OPTIONEN:
        art = '|'.join([w.id for w in x.werte]+(['%g to %g' % (x.regler.von, x.regler.bis)] if x.regler else []))
        wahl.add_argument('--'+x.id.replace('_', '-'), dest=x.id, metavar='VALUE', help='%s: %s' % (x.titel, art.replace('%', '%%')) if not hilfe or in_hilfe(x) else argparse.SUPPRESS)
    for name, tun, hilfe, zweit in (('show', zeigen, 'this Mac and your settings', []), ('check', pruefen, 'check, start nothing', []),
                                    ('start', starten, 'start the game', []), ('env', umgebung_zeigen, 'only print the switches', ['umgebung'])):
        q = u.add_parser(name, parents=[wahl], help=hilfe, description=hilfe, aliases=zweit)
        q.set_defaults(los=tun)
        if name != 'env':       # die Werkstatt fragt mit env, und sie soll nichts davon wissen
            q.add_argument('--set', metavar='NAME=VALUE', action='append', help='one switch of the game, for this one time only and not kept. Can be there more than once (docs/tuning.md)')
        if name in ('check', 'env'):
            q.add_argument('--json', action='store_true', help='as one line of JSON')
        if name == 'check':
            q.add_argument('--env', action='store_true', help='show all switches too')
        if name == 'env':
            q.add_argument('--fitted', action='store_true', help=argparse.SUPPRESS)      # gilt inzwischen immer
        if name == 'start':
            q.add_argument('--benchmark', type=str.lower, choices=('x', 's'), help='4 minutes with a save and settings that are the same on every Mac, as Series X or Series S. '
                           'Your own ones are not touched')
            q.add_argument('--skip-native', action='store_true', help='start even if this version needs "Make native" first (./Start.command shaders all). To look for an error or for a '
                           'test: the game makes the missing shaders while you play, and that can stutter')
            q.add_argument('--for-app', action='store_true', help=argparse.SUPPRESS)
            q.add_argument('--warned', choices=passt.WARNUNG, help=argparse.SUPPRESS)        # das Fenster hat vorher gefragt (room)
    u.add_parser('ready').set_defaults(los=eingerichtet)
    q = u.add_parser('state')         # ohne Hilfetext: nur für die App, steht nicht in der Liste
    q.add_argument('--json', action='store_true')
    q.add_argument('--choice', metavar='JSON')
    q.add_argument('--profile', type=profile.heutige, choices=list(profile.PROFILE))
    q.add_argument('--save', action='store_true')
    q.add_argument('--popup', metavar='ID')
    q.add_argument('--button', metavar='ID')
    q.add_argument('--key', metavar='ACTION=KEY,KEY', action='append')
    q.add_argument('--keys-reset', metavar='ACTION', nargs='?', const='')
    q.add_argument('--f10', metavar='NAME=VALUE', action='append')
    q.add_argument('--pad', metavar='KIND.KEY=VALUE', action='append')
    q.add_argument('--pad-reset', metavar='KIND', nargs='?', const='')
    q.set_defaults(los=lage_zeigen)
    q = u.add_parser('room')          # ebenso
    q.add_argument('--json', action='store_true')
    q.add_argument('--never', action='store_true')
    q.set_defaults(los=platz_zeigen)
    q = u.add_parser('renew')
    q.add_argument('pid', type=int)
    q.add_argument('since')
    q.set_defaults(los=fenster_tauschen)
    q = u.add_parser('game', help='show or choose your copy of the game')
    q.add_argument('path', nargs='?')
    q.set_defaults(los=spiel_waehlen)
    q = u.add_parser('keys', help='which key does what, and put an action on other keys: set ACTION KEY ..., reset ACTION, reset, names')
    q.add_argument('what', choices=('show', 'set', 'reset', 'names'), nargs='?', default='show')
    q.add_argument('action', nargs='?', help='for example foot.jump')
    q.add_argument('keys', nargs='*', metavar='KEY', help='for example Mouse4 Space')
    q.set_defaults(los=tasten_zeigen)
    q = u.add_parser('controller', help='what each button of your controller does, and let it do something else: set dualsense.R1 RT, reset, reset dualsense, show xbox')
    q.add_argument('what', choices=('show', 'set', 'reset'), nargs='?', default='show')
    q.add_argument('name', nargs='?', metavar='KIND.BUTTON', help='for example dualsense.R1, dualsense.car.South, xbox.vibration')
    q.add_argument('value', nargs='?', help='for example RT, none, factory, 80')
    q.set_defaults(los=controller_zeigen)
    q = u.add_parser('alias', help='no longer changes anything, and says why')
    q.add_argument('value', choices=(*umgebung.ALIAS, 'auto'), nargs='?')
    q.set_defaults(los=alias_sagen)
    q = u.add_parser('hanglog', help='for someone whose graphics chip hangs now and then: the session log says where it stopped. on, off, or nothing to see what holds')
    q.add_argument('value', choices=('on', 'off'), nargs='?')
    q.set_defaults(los=hanglog)
    q = u.add_parser('speedlog', help='for someone whose Mac is slower than it should be: the session log gets a table of what takes how long on the graphics chip. on, off, or nothing to see what holds')
    q.add_argument('value', choices=('on', 'off'), nargs='?')
    q.set_defaults(los=speedlog)
    q = u.add_parser('trial', help='for a test when the graphics chip drops out now and then: one thing different, until off or the next update. Without a name it says what holds and what there is')
    q.add_argument('value', choices=(*umgebung.VERSUCHE, 'textures', 'off'), nargs='?')
    q.set_defaults(los=versuch_waehlen)
    q = u.add_parser('shaders', help='shaders for this graphics chip')
    q.add_argument('what', choices=('status', 'all', 'warm'))
    q.set_defaults(los=shader)
    q = u.add_parser('saves', help='which save the next start uses')
    q.add_argument('what', choices=('list', 'original', 'restore', 'take'), nargs='?', default='list')
    q.add_argument('id', nargs='?', metavar='ID or FILE or FOLDER')
    wie = q.add_mutually_exclusive_group()
    wie.add_argument('--play', action='store_true', help='for take: the next start begins with it, also if you have already played here')
    wie.add_argument('--add', action='store_true', help='for take: only add its slots to your save, where a place is free')
    q.set_defaults(los=staende)
    q = u.add_parser('logs', help='session logs')
    q.add_argument('what', choices=('list', 'show', 'pack', 'note', 'share', 'report', 'rescue', 'upload', 'can-upload', 'delete'), nargs='?', default='list')
    q.add_argument('path', nargs='?', help='which log, otherwise the newest')
    q.add_argument('--text', help='what happened (for note, share and pack), or what you did in the scene (for report)')
    q.add_argument('--scene', help='for report, a benchmark others can compare: world, water, street, cell, menu or replay')
    q.add_argument('--copied', action='store_true', help='for share: the window has copied the file, and the message says how to paste it')
    q.add_argument('--yes', action='store_true')
    q.set_defaults(los=logs)
    for name in ('game', 'shaders', 'saves', 'logs'):
        u.choices[name].add_argument('--json', action='store_true', help='as one line of JSON')
    q = u.add_parser('update', help='updates of this repo and of the original')
    q.add_argument('rest', nargs=argparse.REMAINDER)
    q.set_defaults(los=aktualisieren)
    for name, hilfe in (('private', 'the private folder of another Mac: FSR 4 runtime, title notes and the like'),
                        ('fsr4', 'the FSR 4 runtime, from a WinMac on this Mac or from the folder you name')):
        q = u.add_parser(name, help=hilfe)
        q.add_argument('path', nargs='?', metavar='FOLDER')
        q.add_argument('--json', action='store_true', help='one line of JSON per message')
        q.set_defaults(los=einrichten)
    q = u.add_parser('amd', help='FSR 4 and AMD Redstone from their makers, as far as they are missing')
    q.add_argument('--again', action='store_true', help='both anew, even if they are there')
    q.add_argument('--json', action='store_true', help='one line of JSON per message')
    q.set_defaults(los=einrichten, path=None)
    q = u.add_parser('setup', help='build what is missing on this Mac', prefix_chars='\0', add_help=False)      # reicht auch alles mit -- weiter
    q.add_argument('rest', nargs='*')
    q.set_defaults(los=einrichten)
    return p


def main(argv):
    # "Go back to previous version" brach mittendrin ab: Zuerst geht es zu Ende (update.py, weiter). Ist genau das noch einmal gefragt, macht und sagt es update.py selbst
    if (UPDATE.parents[2]/'aus/zurueck/plan.json').is_file() and not {'update', 'back'} <= set(argv):
        sys.path.insert(0, str(UPDATE.parent))
        import update
        if update.weiter():
            os.execv(sys.executable, [sys.executable, '-I', '-B', '-S', '-u', str(HIER/'starter.py'), *argv])
    p = parser(bool({'-h', '--help'} & set(argv)))
    args = p.parse_args(argv)
    if not args.tun:
        args = p.parse_args([*argv, 'show'])
    return args.los(args)


if __name__ == '__main__':
    signal.signal(signal.SIGPIPE, signal.SIG_DFL)
    try:
        sys.exit(main(sys.argv[1:]))
    except (KeyboardInterrupt, EOFError):       # EOFError: Strg+D an einer Frage
        sys.exit(130)
    except (OSError, ValueError, RuntimeError, sp.SubprocessError) as fehler:
        from kern.wache import klartext
        if '--json' in sys.argv or '--for-app' in sys.argv:
            json_zeile(dict(art='error', ok=False, text=klartext(fehler), reason=klartext(fehler)))
        else:
            print('\n'+klartext(fehler), file=sys.stderr, flush=True)
        sys.exit(1)
