#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""HybridMac from the Terminal. The app (tools/starter/app) calls exactly this file, so both can do the same.
Runs with Apple's own Python (/usr/bin/python3, 3.9 or newer), without extra packages.

  starter.py show                      this Mac, your settings, what works here and what is untested
  starter.py check   [options]         check everything and show what would be started. Starts nothing
  starter.py start   [options]         start the game
  starter.py game    [PATH TO .exe]    show or choose your copy of the game
  starter.py shaders status|all|warm   shaders for exactly this graphics chip: progress, prepare all, only prewarm
  starter.py saves   list|original|restore ID|take      which save the next start uses, and which ones other ports on this Mac have
  starter.py saves   take [FILE OR FOLDER] [--play|--add]      copy a save from somewhere else; --play starts from it at once, --add only adds its slots
  starter.py logs    list|show|pack|note|report|upload|delete
  starter.py update  status|check|auto|install|switch|back|original
  starter.py private [FOLDER]          take over the private folder of another Mac, or say what yours has
  starter.py fsr4 [FOLDER]             take over the FSR 4 runtime of a WinMac on this Mac, or of the folder you name, and build it in
  starter.py setup   [options]         build what is missing here, for example the Hybrid. Asks once, before it downloads anything
  starter.py alias   [0|1|2|auto]      for a test when the graphics chip hangs: how memory with two addresses is kept the same (docs/tuning.md)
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
from kern import optionen as o, popups, profile, spiel, umgebung, umstieg     # noqa: E402
from kern.lage import Lage                                    # noqa: E402
from kern.orte import Orte                                    # noqa: E402

UPDATE, EINRICHTEN = HIER.parent/'update/update.py', HIER.parent/'einrichten/einrichten.py'


def sagen(*text):
    print(*text, flush=True)


def json_zeile(wert):
    sagen(json.dumps(wert, ensure_ascii=False, separators=(',', ':')))


def auswahl_lesen(lage, klar=()):
    """Die zuletzt gewünschte Einstellung. Beim ersten Mal das Profil, das zu diesem Mac passt. `klar`: was jemand gerade selbst verlangt. Was dieser Mac gar
    nicht zeigt, zählt nicht: Die Datei kann von einem anderen kommen."""
    try:
        gemerkt = o.gemerkt(json.loads((lage.orte.ordner/'auswahl.json').read_text(encoding='utf-8')))
        wunsch = o.fertig({n: w for n, w in gemerkt.items() if o.gibt_es(n, lage.familie)})
    except (OSError, ValueError, TypeError, AttributeError):
        return profile.anwenden(profile.empfehlung(lage.geraet)[0], o.STANDARD)
    return wunsch if 'controller' in klar else umstieg.gelesen(lage, wunsch)


def auswahl_merken(lage, wunsch):
    """Gibt zurück, was jetzt gespeichert ist: Lässt sich der Umstieg von "Xbox" (umstieg.py) nicht festhalten, ist es weiter das."""
    ordner = lage.orte.ordner
    ordner.mkdir(parents=True, exist_ok=True)
    tmp = ordner/('auswahl.json.%d' % os.getpid())
    schreiben = lambda w: tmp.write_text(json.dumps(w, ensure_ascii=False, indent=1), encoding='utf-8')
    schreiben(wunsch)           # zuerst: Ist die Platte voll, bricht es hier ab, und der Merker bleibt weg
    if not umstieg.festhalten(lage):
        wunsch = dict(wunsch, controller='xbox')
        schreiben(wunsch)
    os.replace(tmp, ordner/'auswahl.json')
    if wunsch['m5_shaders'] == 'on':
        popups.gefragt(lage.orte).touch()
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
    for x in (x for x in o.OPTIONEN if o.gilt(x.id, wahl) and o.gibt_es(x.id, lage.familie)):
        wort = o.marke(x.id, wahl[x.id], wahl, lage)
        grau = {}
        for w in x.werte:
            grund = o.sperre(x.id, w.id, wahl, lage)
            if grund and w.id != wahl[x.id]:
                grau.setdefault(grund, []).append(w.name)
        sagen('  %-20s %-24s %s' % (x.titel, o.zeigen(x.id, wahl[x.id]), wort))
        for grund, namen in grau.items():
            sagen('  %-20s   not here · %s: %s' % ('', ', '.join(namen), grund))
    sagen('  %-20s %-24s' % ('Hang protection', 'not in Original' if wahl['version'] == 'original' else 'always on'))


def zeigen(args):
    lage = Lage.lesen(args.pfade, frisch=True)
    wunsch, wahl, saetze = wuenschen(args, lage)
    kopf(lage, wunsch, wahl)
    sagen(profile.empfehlung(lage.geraet, lage.notizen)[1]+'\n')
    tabelle(wahl, lage)
    for satz in saetze+[x for x in [lage.ungeprueft(), lage.start_fehlt(wahl)] if x]:
        sagen('\n'+satz)
    return 0


def pruefen(args):
    """Alles, was vor einem Start geprüft wird, ohne zu starten und ohne etwas anzulegen."""
    from kern import lauf, original
    lage = Lage.lesen(args.pfade, frisch=True)
    wunsch, wahl, saetze = wuenschen(args, lage)
    lauf.stille()
    fehlt = lage.start_fehlt(wahl)
    if wahl['version'] == 'original':
        e, angaben, befehl = ({}, {}, []) if fehlt else (original.umgebung(lage.orte, wahl), {}, original.befehl(lage.orte))
    else:
        e, angaben = umgebung.bauen(wahl, lage, lage.orte.laeufe/'SESSION')
        befehl = [] if fehlt else umgebung.befehl(wahl, lage.orte, angaben['konsole'])
    if not fehlt:
        lauf.vorbedingungen(lage, wahl)
    if args.json:
        json_zeile(dict(choice=wahl, notes=saetze, details=angaben, env=e, missing=fehlt, command=befehl))
        return 1 if fehlt else 0
    kopf(lage, wunsch, wahl)
    if lage.orte.eigenes():
        sagen('Private folder found: '+', '.join(lage.orte.eigenes()))
    sagen()
    tabelle(wahl, lage)
    for satz in saetze+(umgebung.unterschiede(lage, angaben) if angaben else []):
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
        wunsch = auswahl_merken(lage, wuenschen(args, lage)[0])
        wache.FUER_APP = args.for_app
        for satz in umstieg.saetze(lage, wunsch):       # gleich hier: Gespeichert ist der Umstieg schon, aber der Start kann noch scheitern
            wache.sagen(satz, 'note')
        return lauf.starten(lage, *o.angepasst(wunsch, lage), melden=args.for_app)
    if args.profile or args.version == 'original' or any(getattr(args, n, None) is not None for n in o.NACH_ID if n not in benchmark.FREI):
        raise ValueError('The benchmark always uses its own settings. Only --controller can be added.')
    _, wahl, saetze = wuenschen(args, lage, grund=benchmark.wunsch(args.benchmark, auswahl_lesen(lage)))      # nichts davon wird gemerkt
    if not args.for_app:        # im Fenster steht beides vor dem Start
        if sys.stdin.isatty():
            sagen('Benchmark, %s\n' % benchmark.ART[args.benchmark])
            for i, satz in enumerate(benchmark.schritte(app=False), 1):
                sagen('  %d. %s' % (i, satz))
        if wahl['prewarmed'] != 'on' or benchmark.ohne_shader(lage.orte):
            sagen('\n'+benchmark.OHNE_SHADER % './Start.command shaders all')
        if sys.stdin.isatty():
            input('\nPress Enter to start, Ctrl+C to leave. ')
    return lauf.starten(lage, wahl, saetze, melden=args.for_app, bench=args.benchmark)


def umgebung_zeigen(args):
    """Für andere Werkzeuge: genau die Schalter, mit denen das Spiel hier startet. Grundlage ist das Profil "Standard", nicht die
    letzte Wahl, damit das Ergebnis immer gleich ist. Nur "M3/M4 Experimental Shader Speedup" kommt aus der letzten Wahl, denn davon hängt
    fast jeder Shader ab. Was dieser Mac nicht kann, ist schon heraus: Dafür soll die Werkstatt auch keine Shader vorbereiten."""
    lage = Lage.lesen(args.pfade)
    grund = dict(o.STANDARD, m5_shaders=auswahl_lesen(lage)['m5_shaders'])
    e = umgebung.bauen(wuenschen(args, lage, grund=grund)[1], lage)[0]
    if args.json:
        json_zeile(e)
    else:
        for k in sorted(e):
            sagen('%s=%s' % (k, e[k]))
    return 0


def lage_zeigen(args):
    """Alles, was die App auf einen Blick braucht, als eine JSON-Zeile. Mit --popup hat jemand auf eines der Fenster aus kern/popups.py geantwortet."""
    from kern import fenster, tasten
    sys.path.insert(0, str(UPDATE.parent))
    import update
    lage, knopf = Lage.lesen(args.pfade), popups.STELLT_EIN.get((args.popup, args.button), {})
    klar = dict(json.loads(args.choice or '{}'), **knopf)
    vorher = auswahl_lesen(lage, klar)
    wunsch = o.mitziehen(o.fertig(klar, vorher), klar, lage, vorher)
    if args.profile:
        wunsch = profile.anwenden(args.profile, wunsch)
    if knopf or args.save and (args.choice or args.profile):
        wunsch = auswahl_merken(lage, wunsch)
        if klar.get('controller') == 'keyboard':        # im Fenster ausgewaehlt: Es zeigt die Tasten in diesem Augenblick. Ein Profilwechsel zeigt nichts
            tasten.gezeigt(lage.orte).touch()
    if args.popup == 'm5_shaders':
        popups.gefragt(lage.orte).touch()
    if args.popup == 'update':          # auch bei "Update now": Bricht es ab, soll das Fenster nicht gleich wieder dastehen
        update.spaeter(lage.orte)
    json_zeile(fenster.aufbauen(lage, wunsch, update.stand(lage.orte), update.wartet(lage.orte)))
    return 0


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


def alias_waehlen(args):
    """Für jemanden, der einen Hänger der Karte eingrenzt: gilt ab dem nächsten Start, auch aus dem Fenster, bis `auto`."""
    lage = Lage.lesen(args.pfade)
    datei = umgebung.alias_datei(lage.orte)
    if args.value == 'auto':
        datei.unlink(missing_ok=True)
        for stufe in (2, 1):
            umgebung.alias_aussetzer(lage.orte, stufe).unlink(missing_ok=True)
    elif args.value:
        datei.parent.mkdir(parents=True, exist_ok=True)
        datei.write_text(args.value+'\n', encoding='utf-8')
    e, angaben = umgebung.bauen(auswahl_lesen(lage), lage)
    stufe = angaben['vorsicht']
    sagen('The next start uses WINMAC_M4_VIS_ALIAS=%s, %s.' % (e['WINMAC_M4_VIS_ALIAS'], 'as you chose' if stufe == 'own' else
          'because the graphics chip dropped out before or a session was cut off' if stufe else 'the value for this Mac'))
    if stufe == 1:
        sagen('This is step 1 of 2. If it happens again, more careful settings join in by themselves.')
    elif stufe == 2:
        sagen('This is step 2 of 2: It happened with step 1 too, so our most careful settings are on as well: %s. With ray tracing they cost some speed, and '
              'nobody knows yet if they help.' % ', '.join('%s=%s' % (n, e[n]) for n in umgebung.VORSICHTIG if n in e))
    if stufe in (1, 2):
        sagen('"./Start.command alias auto" goes back to the value for this Mac.')
    return 0


def shader(args):
    from kern import werkstatt
    orte = Orte.lesen(args.pfade)
    if args.what == 'status':
        z = werkstatt.stand(orte)
        if args.json:
            json_zeile(z)
        else:
            sagen(z['text'] or '%d of %d ready for this graphics chip' % (z['ready'], z['total']))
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
        z = [protokoll.angaben(p) for p in alle]
        if args.json:
            json_zeile(z)
        else:
            for x in z:
                sagen('%s   %5.1f MB   %s   %s' % (x['name'], x['bytes']/1e6, '%.1f FPS' % x['fps'] if x['fps'] else x['ended'], x['note']))
            sagen('%d logs, %.1f MB' % (len(z), sum(x['bytes'] for x in z)/1e6))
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
        from kern.lauf import wegwerfen
        wegwerfen(orte, offen[0])
    else:
        # Nur Dateien aus dem eigenen Ordner, gleich wie der Pfad geschrieben ist
        p = next((x for x in alle if not args.path or x.name == Path(args.path).name), None)
        if p is None:
            raise ValueError('There is no such session log.')
        if args.what == 'report':
            z = bericht.machen(p, orte, args.scene or '', args.text or '')
            json_zeile(z) if args.json else sagen('%s\nBoth links open a page in your browser, filled in with this text. Only you can send it there, and then everyone can read it.\n\n'
                                                  'To HybridMac%s:\n%s\n\nTo MetalWatch, which compares how fast such projects run:\n%s' % (
                                                      z['text'], ' (drag the log file into it: %s)' % p if z['attach'] else '', z['issue'], z['link']))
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
    worte = [args.tun, *([args.path] if args.path else []), *(['--json'] if args.json else [])] if args.tun in ('private', 'fsr4') else ['run', *args.rest]
    os.execve(sys.executable, [sys.executable, '-I', '-B', '-u', str(EINRICHTEN), *worte],
              dict(os.environ, **({'WINMAC_HYBRID_PFADE': str(Path(args.pfade).absolute())} if args.pfade else {})))


def parser():
    p = argparse.ArgumentParser(prog='starter.py', description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('--pfade', metavar='FILE', help='another pfade.json (otherwise ~/Library/Application Support/WinMac-Hybrid)')
    u = p.add_subparsers(dest='tun', metavar='COMMAND')
    wahl = argparse.ArgumentParser(add_help=False)
    wahl.add_argument('--profile', type=profile.heutige, choices=list(profile.PROFILE), help='; '.join('%s = %s' % (k, v['name']) for k, v in profile.PROFILE.items()))
    for x in o.OPTIONEN:
        art = '|'.join([w.id for w in x.werte]+(['%g to %g' % (x.regler.von, x.regler.bis)] if x.regler else []))
        wahl.add_argument('--'+x.id.replace('_', '-'), dest=x.id, metavar='VALUE', help='%s: %s' % (x.titel, art.replace('%', '%%')))
    for name, tun, hilfe, zweit in (('show', zeigen, 'this Mac and your settings', []), ('check', pruefen, 'check, start nothing', []),
                                    ('start', starten, 'start the game', []), ('env', umgebung_zeigen, 'only print the switches', ['umgebung'])):
        q = u.add_parser(name, parents=[wahl], help=hilfe, description=hilfe, aliases=zweit)
        q.set_defaults(los=tun)
        if name in ('check', 'env'):
            q.add_argument('--json', action='store_true', help='as one line of JSON')
        if name == 'check':
            q.add_argument('--env', action='store_true', help='show all switches too')
        if name == 'env':
            q.add_argument('--fitted', action='store_true', help=argparse.SUPPRESS)      # gilt inzwischen immer
        if name == 'start':
            q.add_argument('--benchmark', type=str.lower, choices=('x', 's'), help='4 minutes with a save and settings that are the same on every Mac, as Series X or Series S. '
                           'Your own ones are not touched')
            q.add_argument('--for-app', action='store_true', help=argparse.SUPPRESS)
    u.add_parser('ready').set_defaults(los=eingerichtet)
    q = u.add_parser('state')         # ohne Hilfetext: nur für die App, steht nicht in der Liste
    q.add_argument('--json', action='store_true')
    q.add_argument('--choice', metavar='JSON')
    q.add_argument('--profile', type=profile.heutige, choices=list(profile.PROFILE))
    q.add_argument('--save', action='store_true')
    q.add_argument('--popup', metavar='ID')
    q.add_argument('--button', metavar='ID')
    q.set_defaults(los=lage_zeigen)
    q = u.add_parser('game', help='show or choose your copy of the game')
    q.add_argument('path', nargs='?')
    q.set_defaults(los=spiel_waehlen)
    q = u.add_parser('alias', help='for a test when the graphics chip hangs: 0 off, 1 everywhere, 2 only where it is needed, auto what this Mac gets')
    q.add_argument('value', choices=('0', '1', '2', 'auto'), nargs='?')
    q.set_defaults(los=alias_waehlen)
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
    q.add_argument('what', choices=('list', 'show', 'pack', 'note', 'report', 'upload', 'can-upload', 'delete'), nargs='?', default='list')
    q.add_argument('path', nargs='?', help='which log, otherwise the newest')
    q.add_argument('--text', help='what happened (for note and pack), or what you did in the scene (for report)')
    q.add_argument('--scene', help='for report, a benchmark others can compare: world, water, street, cell, menu or replay')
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
    q = u.add_parser('setup', help='build what is missing on this Mac', prefix_chars='\0', add_help=False)      # reicht auch alles mit -- weiter
    q.add_argument('rest', nargs='*')
    q.set_defaults(los=einrichten)
    return p


def main(argv):
    # "Go back to previous version" brach mittendrin ab: Zuerst geht es zu Ende (update.py, weiter). Ist genau das noch einmal gefragt, macht und sagt es update.py selbst
    if (UPDATE.parents[2]/'aus/zurueck/plan.json').is_file() and argv[-2:] != ['update', 'back']:
        sys.path.insert(0, str(UPDATE.parent))
        import update
        if update.weiter():
            os.execv(sys.executable, [sys.executable, '-I', '-B', '-S', '-u', str(HIER/'starter.py'), *argv])
    p = parser()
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
