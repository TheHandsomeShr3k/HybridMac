# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Ein Start des Spiels: prüfen, frische Kopien, Zaun, Wache, Aufzeichnung, Spielstand aufheben, Log packen, aufräumen.

Jeder Start hat seinen eigenen Laufordner. Darin liegt alles, was das Spiel schreibt. Der Original-Spielstand, das
Wine-Profil und der vorgewärmte Speicher werden nie verändert."""
import contextlib
import datetime as dt
import fcntl
import json
import os
import re
import resource
import shutil
import subprocess as sp
import threading
import time

from . import benchmark, bericht, kopie, nachher, nebenbei, optionen as o, original, profile, protokoll, rohlog, umgebung, wache, zaun
from .kopie import muss
from .monitor import Monitor, uhr_ns
from .orte import bauart
from .staende import Staende

FREI = 16*2**30
WIR = 'WinMac Hybrid'       # Kennung in Start.json: Nur solche Laufordner räumt der Starter später auf
LIEGT_NOCH = 'A part of the game is still running. Please restart your Mac before you play again.'
BELEGT = 'The game, a test, an update or the shader work is running already. Please start again when it is done.'


def stille():
    os.umask(0o077)
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))


def jetzt():
    return dt.datetime.now(dt.timezone.utc).isoformat()


def schreiben(p, wert):
    """In einem Zug: Auch nach einem Stromausfall steht die Datei ganz da oder gar nicht."""
    neu = p.with_name(p.name+'.neu')
    with neu.open('w', encoding='utf-8') as aus:
        json.dump(wert, aus, sort_keys=True, ensure_ascii=False, indent=2)
        aus.write('\n')
    os.replace(neu, p)


def vorhanden(p):
    """Der Ordner selbst oder der nächste darüber, den es schon gibt."""
    while not p.exists():
        p = p.parent
    return p


def platz(orte):
    muss(shutil.disk_usage(vorhanden(orte.laeufe)).free >= FREI, 'Less than 17 GB are free on this disk. Please make room first.')


def vorbedingungen(lage, wahl, bench=None):
    """Alles, was vor einem Start stimmen muss. Schreibt nichts."""
    orte = lage.orte
    platz(orte)
    if wahl['version'] == 'original':
        return
    f = orte.hybrid
    zaun.pfade_ok(lage, wahl)
    kopie.profil_ok(f.prefix)
    quelle = None if bench else Staende(orte).quelle()[0]
    if quelle:
        kopie.abdruck(quelle)
    muss(f.prozessor in bauart(orte.msc), "Apple's shader converter does not fit this version.")
    laufwerk = vorhanden(orte.laeufe).stat().st_dev
    quellen = [f.prefix]+([f.warmcache] if f.warmcache and f.warmcache.is_dir() else [])
    muss(all(p.stat().st_dev == laufwerk for p in quellen),
         'The folder for sessions has to be on the same disk as the Wine profile and the prepared shaders. Otherwise every start '
         'would really copy about 10 GB.')
    sp.run(['/usr/bin/codesign', '--verify', '--strict', f.so], check=True, env=kopie.SYSENV, capture_output=True, timeout=12)


def laeuft_schon(namen):
    procs = sp.run(['/bin/ps', '-A', '-o', 'comm='], capture_output=True, text=True, env=kopie.SYSENV, errors='replace', timeout=8).stdout
    return bool(namen) and bool(re.search(r'(?im)(?:^|[/\\])(?:%s)\s*$' % '|'.join(map(re.escape, namen)), procs))


def frei(p):
    """Hält gerade niemand diese Sperrdatei? Nimmt sie nicht."""
    try:
        with p.open('rb') as f:
            fcntl.flock(f, fcntl.LOCK_SH | fcntl.LOCK_NB)
        return True
    except BlockingIOError:
        return False
    except OSError:
        return True


def belegt(orte):
    """Läuft gerade etwas von uns? Für die Anzeige."""
    return not frei(orte.ordner/'starter.lock')


@contextlib.contextmanager
def allein(orte, spiel=True):
    """Nur eins zur gleichen Zeit: Spiel, Shader-Werkstatt oder Update, auch wenn ein anderes Paket auf diesem Mac das Spiel
    startet (`sperren` in pfade.json)."""
    orte.ordner.mkdir(parents=True, exist_ok=True)
    eigene = orte.ordner/'starter.lock'
    eigene.touch(mode=0o600, exist_ok=True)
    with contextlib.ExitStack() as stapel:
        for p in (eigene, *orte.sperren):
            if not p.is_file():
                continue
            f = stapel.enter_context(p.open('rb'))
            try:
                fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as ex:
                raise RuntimeError(BELEGT) from ex
        if spiel:
            muss(all(map(frei, orte.speicher.glob('*/werkstatt/sperre'))), BELEGT)
        namen = {orte.exe_name, orte.hybrid.exe and orte.hybrid.exe.name}
        muss(not laeuft_schon(sorted(n for n in namen if n)), 'The game is already running. It will not be closed.')
        yield


def bereiten(run, lage, wahl, bench=None):
    """Die Kopien, auf denen gespielt wird. Ein Benchmark hat seinen eigenen Spielstand."""
    orte, f = lage.orte, lage.orte.hybrid
    if wahl['fsr4'] == 'on':
        orte.fsr4_anpassen()
    w = run/'Spielkopie'
    for d in (w, w/'home', w/'tmp'):
        d.mkdir(mode=0o700)
    kopie.ordner_kopieren(f.prefix, w/'prefix', run)
    kopie.profil_ok(w/'prefix')
    staende = Staende(orte)
    quelle, art = (benchmark.auspacken(w/'benchmark'), 'benchmark') if bench else staende.quelle()
    aus = dict(spielstand=None, spielstand_art=art, vorgewaermt=wahl['prewarmed'] == 'on', gelernt=0)
    if quelle:
        aus['spielstand'] = kopie.spielstand_dazu(quelle, w/'prefix', staende.ziel, run)
    if aus['vorgewaermt']:
        kopie.ordner_kopieren(f.warmcache, w/'cache', run)
        aus['gelernt'] = kopie.gelerntes_dazu(w/'cache', kopie.gelernt_ordner(orte, umgebung.familie(lage)))
    else:
        (w/'cache').mkdir(mode=0o700)
        if f.warmcache and (f.warmcache/'images').is_dir():     # nur Kopien der Spielprogramme, keine Shader
            kopie.ordner_kopieren(f.warmcache/'images', w/'cache/images', run)
    return aus


def uebersicht(lage, wahl, angaben, saetze, bench=None):
    if bench:
        wache.sagen('Benchmark, '+benchmark.ART[bench])
    if wahl['version'] == 'original':
        wache.sagen('Original WinMac %s, %s' % (original.stand(lage.orte)['tag'], o.zeigen('console', wahl['console'])))
        wache.sagen(original.OHNE_SCHUTZ, 'note')
    else:
        (ab, ah), (ib, ih) = angaben['ausgabe'], angaben['innen']
        ziel = bericht.ziel(wahl)
        wache.sagen('%s, %s, %d × %d → %d × %d, FSR 4 %s, ray tracing %s, draw distance %s, pedestrians %s, traffic %s%s%s%s' % (
            o.zeigen('version', wahl['version']), o.zeigen('console', wahl['console']), ib, ih, ab, ah, wahl['fsr4'], wahl['raytracing'],
            *(o.zeigen(n, wahl[n]) for n in ('draw_distance', 'pedestrians', 'traffic')),
            '' if ziel == 30 else ', frame limit %d FPS' % ziel if ziel else ', no frame limit', ', HDR on'*(wahl['hdr'] == 'on'),
            ', M3/M4 Experimental Shader Speedup on'*(wahl['m5_shaders'] == 'on')))
        wache.sagen('Hang protection is on. The screen and the Mac stay awake while the game runs.')
    for satz in saetze:
        wache.sagen(satz, 'note')
    gross = nebenbei.grosse_programme()
    if gross and (lage.geraet.get('ram_gib') or 0) <= 32:
        wache.sagen('Still open: %s. The game is short of that memory. Quit with Cmd+Q.' % ', '.join('%s (%s GB)' % (n, v) for v, n in gross),
                    'note')
    if nebenbei.speicher_knapp():
        wache.sagen('Memory is short already. Please quit other programs first.', 'note')


def spielen(run, lage, wahl, e, meta, cmd, server, w, end):
    """Startet das Spiel und begleitet es bis zum Ende. `server`: Aufruf des wineserver dieses Laufs."""
    orte, eigene = lage.orte, wahl['version'] != 'original'
    schreiben(run/'env.json', e)
    schreiben(run/'Start.json', dict(meta, start_utc=jetzt(), monotonic_ns=uhr_ns(), command=cmd, strom=nebenbei.strom()))
    job = mon = w_ = ablauf = None
    with (run/'Spiel.log').open('xb') as log, (run/'Monitor.log').open('xb') as err:
        def rufen(*was, zeit):
            return sp.run(server+list(was), env=e, cwd=w, timeout=zeit, stdin=sp.DEVNULL, stdout=err, stderr=sp.STDOUT).returncode

        def beenden():
            # Erst alle Prozesse dieses Laufs über seinen eigenen wineserver, dann nötigenfalls den eigenen Kindprozess.
            with contextlib.suppress(sp.TimeoutExpired, OSError):
                rufen('-k', zeit=8)
            time.sleep(1)
            if job is not None and job.returncode is None:
                job.kill()
        try:
            try:
                end['starter'] = nebenbei.starter_nach_vorn()
            except (OSError, ValueError) as ex:
                end['starter'] = str(ex)
            seit = time.time()
            wache.zeichen_im_spiel(lambda: wache.abbruch(lambda: job is None or job.returncode is None, beenden, end))
            job = sp.Popen(cmd, cwd=w, env=e, stdin=sp.DEVNULL, stdout=log, stderr=sp.STDOUT)
            end.update(pid=job.pid, fenster={}, gestartet=True)
            wache.sagen('The game is starting. %s' % ('Please leave this window open.' if wache.FUER_APP else
                        'Please leave the Terminal open. Ctrl+C quits the game.'), 'running', pid=job.pid)
            threading.Thread(target=nebenbei.spiel_nach_vorn, args=(run, job, end['fenster'], wahl['display'] == 'gamemode'),
                             daemon=True).start()
            threading.Thread(target=rohlog.aufpassen, args=(run/'Spiel.log', job), daemon=True).start()
            wache.wach_halten(job.pid)
            if meta.get('benchmark'):
                def genug():        # wie "Quit game", nur drueckt hier niemand darauf
                    end['abbruch'] = time.strftime('%H:%M:%S')
                    threading.Thread(target=beenden, daemon=True).start()
                ablauf = benchmark.Ablauf(genug)
                threading.Thread(target=ablauf.vorn_zaehlen, args=(job,), daemon=True).start()
            w_ = wache.Wache(orte, run, job, beenden, mit=ablauf)
            w_.start()
            if wahl['log'] == 'on':
                mon = Monitor(job.pid, run, stufe=wahl['log_level'])
                mon.start()
            end['game_exit'] = job.wait()
        finally:
            wache.zeichen_aus()
            if job is not None and job.returncode is None:      # nur nach einem unerwarteten Fehler hier: das Spiel nicht allein weiterlaufen lassen
                beenden()
                with contextlib.suppress(sp.TimeoutExpired):
                    end['game_exit'] = job.wait(10)
            end.update(exit_utc=jetzt(), exit_monotonic_ns=uhr_ns(), strom=nebenbei.strom())
            if mon is not None:
                end['ram_ok'] = mon.halt()
            if job is not None and job.poll() is not None:
                try:
                    end['server_exit'] = rufen('-w', zeit=18)
                except (sp.TimeoutExpired, OSError) as exc:
                    end['server_error'] = str(exc)
                    beenden()       # ein Rest von Wine lief noch
                    try:
                        end['server_exit_2'] = rufen('-w', zeit=10)
                    except (sp.TimeoutExpired, OSError):
                        end['rest_laeuft'] = True
            if w_ is not None:
                end['wache'] = w_.urteil(end.get('game_exit'), 'abbruch' in end)
            if ablauf is not None:
                try:
                    end['benchmark'] = ablauf.ergebnis()
                except Exception as ex:         # wie in Wache.mitlesen: Der Abschluss, auch der nach einem Haenger, geht vor
                    end['benchmark'] = dict(fertig=False, sekunden=0, fehler=repr(ex))
            if job is not None and job.returncode is not None:
                with contextlib.suppress(OSError):
                    rohlog.glaetten(run/'Spiel.log')
            if eigene:
                try:
                    end['belege'], end['protokoll'] = nachher.belege(run/'Spiel.log', wahl)
                    end['bildrate'] = nachher.bildrate(run/'Spiel.log')
                    end['gebremst'] = nachher.gebremst(nachher.auftraege(run/'Spiel.log'))
                except (OSError, ValueError) as ex:
                    end['belege_fehler'] = str(ex)
            end['end_utc'] = jetzt()
            schreiben(run/'Ende.json', dict(end))
    haenger = (end.get('wache') or {}).get('haenger')
    if haenger or (end.get('benchmark') or {}).get('fertig'):
        with contextlib.suppress(OSError, ValueError):
            nebenbei.starter_nach_vorn()        # damit die Meldung oder das Ergebnis zu sehen ist
    if haenger:
        wache.sagen('One moment, checking the graphics chip …', 'step')
        with contextlib.suppress(OSError, ValueError):
            blick = nachher.nach_haenger(run, seit, haenger, w_.nachsicht and job.returncode is not None and not end.get('rest_laeuft'))
            schreiben(run/'Notbremse.json', blick)
            end['wache']['gesperrt'] = blick['gesperrt']
            if not blick['gesperrt']:
                wache.merkdatei(orte).unlink(missing_ok=True)
                if end['wache'].get('zuletzt'):         # beendet hat es der Mensch, und die Karte ist frei: ein Aussetzer wie jeder andere
                    end['wache'].update(haenger=None, fehler=False, weiter=end['wache']['weiter']+1)
                    schreiben(run/'Ende.json', dict(end))
            elif w_.nachsicht:
                wache.merken(orte, run.name, haenger)       # erst jetzt steht fest, dass es auch die anderen Pakete angeht
    return end


def abschluss(run, wahl, end):
    """Was der Lauf gezeigt hat, in wenigen Sätzen."""
    if wahl['version'] == 'original':
        pass
    elif not (end.get('wache') or {}).get('bilder'):
        zeilen = nachher.letzte_zeilen(run/'Spiel.log')
        if zeilen and end.get('game_exit') and not end.get('abbruch'):
            wache.sagen('There was not a single picture. The log ends like this:\n  '+'\n  '.join(zeilen), 'note')
    else:
        r = end.get('bildrate')
        if end.get('benchmark'):
            wache.sagen(benchmark.satz(end['benchmark']), 'note')
        elif r:
            wache.sagen('%d minutes played, %.1f frames per second on average. 99 of 100 frames were there within %s ms.' % (
                round(r['sekunden']/60), r['fps'], r['p99_ms']), 'note')
            if r.get('erzeugt'):
                wache.sagen('Frame generation showed %.1f more per second in between. They are not in this number.' % r['erzeugt_fps'], 'note')
        t = end.get('gebremst')
        if t:
            wache.sagen('From minute %d on the graphics chip needed %.1f times as long for the same work. macOS slows it down when the Mac gets hot, in Low Power '
                        'Mode, and on some Macs in Game Mode.%s' % (t['ab_s']//60+1, t['mal'], ' To play without Game Mode, choose Screen: Window.'*(wahl['display'] == 'gamemode')),
                        'note')
        ja, p = end.get('belege') or {}, end.get('protokoll') or {}
        fehlt = [o.NACH_ID[n].titel for n, ok in ja.items() if not ok]
        if fehlt:
            wache.sagen("The game's log does not show these settings the way you chose them: %s." % ', '.join(fehlt), 'note')
        elif ja:
            wache.sagen("The game's log confirms the settings (%s)." % ', '.join(o.NACH_ID[n].titel for n in ja), 'note')
        if p.get('keine_zwischenbilder'):
            wache.sagen('Frame generation made no frame. The log says: '+p['keine_zwischenbilder'], 'note')
        if p.get('kein_hdr'):
            wache.sagen('There was no HDR picture: %s. The game ran with its usual one.' % p['kein_hdr'], 'note')
        if p.get('zu_klein'):
            wache.sagen('Careful, the game rendered below 1280 × 720 (%d × %d).' % tuple(p['innen']), 'note')
        if p.get('metalfx_ohne_signatur'):
            wache.sagen('MetalFX only ran in its simple form, because Wine has no valid signature on this Mac. The picture shimmers then.',
                        'note')
        if p and not p.get('schutz'):
            wache.sagen('The hang protection in the graphics bridge did not report. Please build the bridge again before you play on.', 'note')
    if end.get('rest_laeuft'):
        wache.sagen(LIEGT_NOCH, 'note')


def ueberstanden(end):
    """Die Grafikkarte hat ausgesetzt, und danach arbeitete sie weiter (wache.py)."""
    w = end.get('wache') or {}
    return bool(w.get('weiter')) and not w.get('haenger')


def sauber_zu_ende(end):
    p = end.get('protokoll') or {}
    return (not (end.get('wache') or {}).get('haenger') and not end.get('rest_laeuft') and
            (end.get('game_exit') == 0 or bool(end.get('abbruch'))) and (not p.get('fehler_karte') or ueberstanden(end)) and not p.get('absturz_programm'))


def lernen(run, lage, wahl, meta, end):
    """Neu gebaute Grafikprogramme für den nächsten Start, nur nach einem guten Ende. Hat die Grafikkarte zwischendurch ausgesetzt, gelten sie genauso:
    Übersetzer und Metal bauen sie auf dem Prozessor, und jede Datei bekommt ihren Namen erst, wenn sie ganz geschrieben ist. Ein Benchmark lernt nichts,
    damit der nächste genauso beginnt."""
    if (end.get('game_exit') != 0 or not sauber_zu_ende(end) or not end.get('protokoll') or not (meta.get('kopie') or {}).get('vorgewaermt')
            or meta.get('benchmark')):
        return
    f = lage.orte.hybrid
    try:
        n, warum = kopie.lernen(run/'Spielkopie/cache', f.warmcache, kopie.gelernt_ordner(lage.orte, umgebung.familie(lage)))
        if n or warum:
            wache.sagen(warum or 'New shader programs kept for the next start: %d' % n, 'note')
    except (OSError, ValueError) as err:
        wache.sagen('New shader programs were not kept: '+wache.klartext(err), 'note')


def wegwerfen(orte, ordner):
    """Einen eigenen Ordner löschen, ohne dass jemand darauf wartet: rund 70.000 Dateien dauern einige Sekunden."""
    if ordner.is_dir() and not ordner.is_symlink():
        alt = orte.laeufe/('.alt-%d-%d' % (os.getpid(), time.monotonic_ns()))
        ordner.rename(alt)
        sp.Popen(['/bin/rm', '-rf', str(alt)], stdin=sp.DEVNULL, stdout=sp.DEVNULL, stderr=sp.DEVNULL, start_new_session=True)


def aufheben(run, orte, wahl, meta, end):
    """Nach dem Spiel: Spielstand übernehmen, Log packen, Kopien wegräumen. Läuft auch nach, wenn der Mac mitten im Spiel ausging."""
    profil = run/'Spielkopie/prefix'
    if wahl['version'] != 'original' and profil.is_dir() and not meta.get('benchmark'):
        try:
            satz = Staende(orte).aufheben(profil, (meta.get('kopie') or {}).get('spielstand'))
            if satz:
                wache.sagen(satz, 'note')
        except (OSError, ValueError, sp.SubprocessError) as err:        # dann bleibt die Kopie liegen, nichts geht verloren
            wache.sagen('Your progress could not be saved: %s The session folder stays: %s' % (wache.klartext(err), run), 'note')
            return
    gut, gepackt = sauber_zu_ende(end) and not ueberstanden(end), False      # nach einem Aussetzer bleibt das Protokoll zum Schicken da
    if wahl['log'] == 'on':
        wache.sagen('Packing the session log …', 'step')
        try:
            z = protokoll.packen(run, orte)
            gepackt = True
            wache.sagen('Session log ready: %s (%.1f MB)' % (z['path'], z['bytes']/1e6), 'log', log=z)
        except Exception as err:        # auch ein Fehler von uns: Sonst scheitert an diesem Ordner jeder weitere Start
            wache.sagen('The session log could not be saved: %s The raw files stay here: %s' % (wache.klartext(err), run), 'note')
    if end.get('rest_laeuft'):
        return
    if gepackt or gut and wahl['log'] == 'off':
        wegwerfen(orte, run)
    else:
        wegwerfen(orte, run/'Spielkopie')
        (run/'fertig').touch()
        if wahl['log'] == 'off':
            wache.sagen('%s You can still save its log%s.' % (
                'The graphics chip dropped out in this session%s.' % (', and the game went on'*(not end['wache'].get('zuletzt'))) if ueberstanden(end) else 'This session did not end cleanly.',
                '' if wache.FUER_APP else ': starter.py logs pack'), 'log', offer=str(run))


def nachholen(orte):
    """Was frühere Läufe liegen ließen, weil der Mac ausging oder der Starter beendet wurde: Spielstand retten, dann aufräumen.
    Läufe mit Fehler ohne Log bleiben, aber nur die drei neuesten. Rückgabe: Ging der Mac mit "M3/M4 Experimental Shader Speedup" aus? Dann kam
    die Wache nicht mehr dazu, es auszuschalten, und es geschieht hier. Ebenso das Alias-Bit auf M3 und M4 (wache.py, ohne_alias): umgebung.py sieht
    selbst danach, so gilt es schon für diesen Start."""
    ausgeschaltet = False
    for alt in orte.laeufe.glob('.alt-*') if orte.laeufe.is_dir() else ():
        shutil.rmtree(alt, ignore_errors=True)
    laeufe = protokoll.unsere_laeufe(orte)
    for run in [r for r in laeufe if not protokoll.gespielt(r)]:        # beim Kopieren abgebrochen
        laeufe.remove(run)
        wegwerfen(orte, run)
    # Benchmarks nach hinten, darin steckt kein eigener Spielstand
    laeufe.sort(key=lambda r: 'benchmark' in json.loads((r/'Start.json').read_text(encoding='utf-8')))
    for i, run in enumerate(laeufe):
        if (run/'fertig').exists():
            if i >= 3:
                wegwerfen(orte, run)
            continue
        try:
            meta = json.loads((run/'Start.json').read_text(encoding='utf-8'))
            end = json.loads((run/'Ende.json').read_text(encoding='utf-8')) if (run/'Ende.json').is_file() else {}
            if not end:
                if i == 0:
                    wache.sagen('Your last session was cut off. Checking what can be saved …', 'step')
                m5, alias = wache.zurueck(orte, run), wache.ohne_alias(orte, run)
                ausgeschaltet = ausgeschaltet or bool(m5)
                for satz in filter(None, (m5, alias)):
                    wache.sagen(satz.strip(), 'note')
            if i:       # nur der neueste Lauf kann noch den neuesten Spielstand haben
                (run/'fertig').touch()
                wegwerfen(orte, run/'Spielkopie')
            else:
                aufheben(run, orte, o.fertig(o.gemerkt(meta['wahl'])), meta, end)
        except (OSError, ValueError, KeyError) as err:
            wache.sagen('An older session folder could not be tidied up: %s' % wache.klartext(err), 'note')
    return ausgeschaltet


def starten(lage, wahl, saetze=(), melden=False, bench=None):
    """Rückgabe: 0 = gutes Ende, 78 = gesperrt bis zum Mac-Neustart, sonst der Code des Spiels. `bench`: 'x' oder 's', der eingebaute Benchmark."""
    wache.FUER_APP = melden
    stille()
    wache.zeichen_an()
    orte, end, eigene = lage.orte, {}, wahl['version'] != 'original'
    gesperrt = wache.gesperrt(orte)
    if gesperrt:
        wache.sagen('\n'+gesperrt, 'hang')
        return wache.GESPERRT
    fehlt = benchmark.fehlt(bench, wahl, lage) if bench else lage.start_fehlt(wahl)
    muss(not fehlt, fehlt)
    with allein(orte):
        if nachholen(orte):
            wahl = dict(wahl, m5_shaders='off')         # gleich für diesen Start
        vorbedingungen(lage, wahl, bench)
        run = orte.laeufe/('%s_%s_%d' % (dt.datetime.now().strftime('%Y%m%d-%H%M%S-%f'), o.zeigen('version', wahl['version']), os.getpid()))
        e, angaben = umgebung.bauen(wahl, lage, run) if eigene else (original.umgebung(orte, wahl), {})
        if bench and benchmark.feste_uhr(lage):
            e[benchmark.UHR] = str(benchmark.gespeichert()+3600)        # im Spiel ist es immer eine Stunde nach dem Speichern
        uebersicht(lage, wahl, angaben, saetze, bench)
        run.mkdir(mode=0o700, parents=True)
        schreiben(run/'Start.json', dict(starter=WIR))      # so erkennt ihn der nächste Start als unseren, falls gleich der Strom ausfällt
        meta = dict(starter=WIR, wahl=wahl, angaben=angaben, geraet=lage.geraet, profil=profile.profil_von(wahl))
        if bench:
            meta['benchmark'] = dict(profile=bench, differs=benchmark.anders(bench, wahl)+benchmark.dazu(lage, angaben), save=benchmark.SUMME[:8])
        wache.sagen('Making fresh copies of the Wine profile, %s and the prepared shaders …' % ('the save of the benchmark' if bench else 'your save')
                    if eigene else 'Getting ready …', 'step')
        try:
            neben = nebenbei.Fremdlast()
            if eigene:
                meta['kopie'] = bereiten(run, lage, wahl, bench)
                args = zaun.bauen(run, lage, wahl)
                f = orte.hybrid
                cmd, server, w = args+umgebung.befehl(wahl, orte, angaben['konsole']), args+[str(f.server)], run/'Spielkopie'
            else:
                quelle, ziel = original.spielstand(orte)
                if quelle:
                    ziel.parent.mkdir(parents=True, exist_ok=True)
                    kopie.ordner_kopieren(quelle, ziel, original.ordner(orte).resolve())
                baum = original.baum(orte)
                cmd, server, w = original.befehl(orte), zaun.nur_netz()+['/usr/bin/env', 'WINEPREFIX=%s' % (baum/'target/wineprefix-play'),
                                                                         str(baum/'target/wine-cx/bin/wineserver')], baum
            meta['fremdlast'] = neben.ergebnis()
            platz(orte)
            spielen(run, lage, wahl, e, meta, cmd, server, w, end)
            abschluss(run, wahl, end)
            if eigene:
                lernen(run, lage, wahl, meta, end)
        finally:
            if end.get('gestartet'):
                wache.schlusswort(run, end)
            else:
                wegwerfen(orte, run)        # das Spiel lief hier nie, die Kopien braucht niemand
        aufheben(run, orte, wahl, meta, end)
        if (end.get('benchmark') or {}).get('fertig') and not melden:
            wache.sagen('The result, and a message that is filled in: ./Start.command logs report')
    code = end.get('game_exit')
    if (end.get('benchmark') or {}).get('fertig') and sauber_zu_ende(end):
        code = 0        # der Starter hat es selbst geschlossen
    return 1 if code is None else code if 0 <= code <= 255 else 1
