# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Was man im Starter einstellen kann: jede Option mit ihrem echten Schalter und der Stelle im Quelltext, dazu, was
davon wirklich schon gefahren wurde und was sich ausschliesst. Die Profile stehen in profiles.json (profile.py).

Ein Schalter steht hier nur, wenn unser Programm oder die Bruecke ihn liest (pruefen/test_belege.py sucht jede Stelle).
"tested" heisst: so lief das Spiel am 24.12.2026 auf einem M5 Pro mit genau diesem Stand. Rechnen und Lesen zaehlt nicht.
Alles, was ein Mensch zu sehen bekommt, ist Englisch."""
from typing import NamedTuple, Optional, Tuple

TESTED, OLDER, UNTESTED = 'tested', 'older', 'untested'
KLEINSTES_BILD = (1280, 720)     # innen nie kleiner, gleich mit welcher Wahl
GEHOLTE_NOTIZEN_GEFAHREN = True       # lief FSR 4 bei Series X schon mit den Angaben zum Spiel, die Setup holt? Ja, am 25.12.2026 auf einem M5 Pro
EIGENES_WINE_GEFAHREN = False    # ist das ARM64-Wine, das Setup selbst baut, im Spiel so gut geprueft wie das aus CrossOver? Bis dahin sagt es der Starter dazu
AUSGABE = {'1080p': (1920, 1080), '1440p': (2560, 1440)}


class Wert(NamedTuple):
    id: str
    name: str
    text: str = ''      # was genau dieser Wert bedeutet, ein bis zwei Saetze


class Regler(NamedTuple):
    von: float
    bis: float
    schritt: float


class Beleg(NamedTuple):
    schalter: str       # Name der Umgebungsvariable, '' = kein Schalter im Programm
    datei: str          # Datei im Repo
    stelle: str         # Text, der dort steht


class Option(NamedTuple):
    id: str
    titel: str
    karte: str
    werte: Tuple[Wert, ...]
    text: str
    belege: Tuple[Beleg, ...]
    regler: Optional[Regler] = None


AN_AUS = (Wert('on', 'On'), Wert('off', 'Off'))
HOOKS, POP = 'apps/winmac/src/hooks.rs', 'crates/winmac-hle/src/population.rs'
BRUECKE = 'tools/macos/metal-bridge.sh'
PAD, PADWAHL = 'crates/winmac-hle/src/modules/gameinput.rs', 'crates/winmac-hle/src/modules/gameinput_controller.rs'

OPTIONEN = (
    Option('version', 'Version', 'game',
           (Wert('hybrid', 'Hybrid', 'Wine and the graphics bridge run natively, only the game and WinMac itself are translated.'),
            Wert('original', 'Original', 'The unchanged WinMac by its author, installed next to this one. It uses its own settings, only generated frames are off.')),
           'Which build of WinMac runs the game.',
           (Beleg('', 'tools/starter/kern/orte.py', 'class Fassung'),)),
    Option('console', 'Console', 'game', (Wert('x', 'Series X'), Wert('s', 'Series S')),
           'The console the game believes it runs on. Series S shows less detail, needs less memory and stops at 1080p.',
           (Beleg('', 'apps/winmac/src/main.rs', 'console: Console'),
            Beleg('WINMAC_HUD_1080P', 'crates/winmac-loader/src/resolution.rs', 'pub fn hud_1080p_wanted'),
            Beleg('WINMAC_PRESENT_COMPOSITE', 'crates/winmac-gpu/src/queue.rs', 'WINMAC_PRESENT_COMPOSITE=1'))),
    Option('controller', 'Controller', 'game',
           (Wert('dualsense', 'Controller', 'DualSense, DualShock 4, Xbox and every other controller that macOS knows. Only a DualSense is tested so far. '
                 'Keyboard and mouse work beside it.'),
            Wert('xbox', 'Controller through Wine', 'Only if yours does not work with the first choice. Keyboard and mouse work beside it.'),
            Wert('keyboard', 'Keyboard and mouse', 'Click into the game once, then the mouse moves the camera. In a car press G, '
                 'then W is gas and S brakes. The guide lists all keys.')),
           'What you play with. "Keyboard and mouse" ignores connected controllers. With the keys press G in a car: then W is gas and S brakes.',
           (Beleg('WINMAC_CONTROLLER', PADWAHL, 'fn choice_from'),
            Beleg('WINMAC_NATIVE_PADS', PADWAHL, 'fn pads_from'),
            Beleg('WINMAC_HOST_PADS', PAD, 'fn host_pads'),
            Beleg('WINMAC_ONE_PAD', 'crates/winmac-hle/src/modules/gameinput_mac.rs', 'fn one_pad_from_env'),
            Beleg('WINMAC_PAD_RESCUE', PADWAHL, 'fn rescue_on'),
            Beleg('WINMAC_HOST_KEYS', PAD, 'WINMAC_HOST_KEYS'),
            Beleg('WINMAC_MOUSE_PAD', PAD, 'WINMAC_MOUSE_PAD'))),
    Option('display', 'Screen', 'game',
           (Wert('gamemode', 'Full screen, Game Mode'), Wert('fullscreen', 'Full screen'), Wert('window', 'Window')),
           'macOS turns Game Mode on by itself when the game starts from an app, fills the screen and is in front. '
           'There is no switch for it in the program.',
           (Beleg('WINMAC_FULLSCREEN', 'crates/winmac-hle/src/modules/lifecycle.rs', 'WINMAC_FULLSCREEN'),
            Beleg('', 'tools/starter/kern/orte.py', 'def programm'))),
    Option('output', 'Output', 'picture', (Wert('1080p', '1080p'), Wert('1440p', '1440p')),
           'The size of the finished picture.',
           (Beleg('WINMAC_OUTPUT', 'crates/winmac-loader/src/resolution.rs', 'pub const SWITCH: &str = "WINMAC_OUTPUT"'),)),
    Option('inner', 'Rendered at', 'picture',
           (Wert('1280x720', '1280 × 720'), Wert('1472x828', '1472 × 828'), Wert('game', "The game's choice")),
           'The size the game renders at before upscaling, never below 1280 × 720. At 1080p there is only this one size. '
           "At 1440p it is 1472 × 828 or the game's own choice (two thirds, about 1707 × 960).",
           (Beleg('WINMAC_UPSCALER_MODE', HOOKS, 'fn render_dimensions'),
            Beleg('WINMAC_SERIES_X_TEMPORAL', HOOKS, 'fn series_x_temporal_scale'),
            Beleg('WINMAC_TEST_SERIES_X_1440', HOOKS, 'WINMAC_TEST_SERIES_X_1440'))),
    Option('fsr4', 'FSR 4', 'picture', AN_AUS,
           "Upscaling with FSR 4.1.2. It needs an M5 chip or newer and AMD's runtime, which may not be part of this project. Off uses Apple's MetalFX "
           "instead. With Series X both also need title notes, numbers from the game that Setup can get: without them the game uses its own upscaler.",
           (Beleg('WINMAC_FSR4', BRUECKE, 'static int fsr4_requested'),
            Beleg('WINMAC_FIDELITYFX_METALFX', 'crates/winmac-hle/src/modules/fidelityfx.rs', 'WINMAC_FIDELITYFX_METALFX'))),
    Option('sharpness', 'Sharpness', 'picture', (Wert('game', "The game's choice"),),
           'Sharpening after upscaling, with FSR 4 and with MetalFX. Any value above 0 adds a pass over the whole picture.',
           (Beleg('WINMAC_METALFX_SHARPNESS', BRUECKE, 'WINMAC_METALFX_SHARPNESS'),), Regler(0, 100, 5)),
    Option('frame_generation', 'Frame generation', 'picture', AN_AUS,
           'MetalFX makes one picture between every two real ones. It is meant to look smoother, but the game gets no faster: it costs graphics time and a little '
           'input delay, and fast pans can show streaks. F10 switches it in the game.',
           (Beleg('WINMAC_METALFX_FG', BRUECKE, 'static void mfx_fg_init_once'),
            Beleg('WINMAC_METALFX_FG_EXPLICIT', 'crates/winmac-hle/src/settings.rs', 'fn launch_pick'))),
    Option('frame_generation_cleanup', 'FG motion clean-up', 'picture', AN_AUS,
           'Only with frame generation. Mends the motion the game hands over, for less flicker around moving things.',
           (Beleg('WINMAC_METALFX_FG_CLEAN', BRUECKE, 'static int fg_clean_env'),)),
    Option('raytracing', 'Ray tracing', 'picture', AN_AUS,
           'Rays on the graphics chip, from M3 on. It needs the ray tracing programs that Setup builds on your Mac. '
           'Off uses estimated light instead.',
           (Beleg('WINMAC_METAL_RT', 'crates/winmac-gpu/src/mac_switches.rs', 'pub fn metal_rt_only'),
            Beleg('WINMAC_AMBIENT', 'crates/winmac-gpu/src/ambient.rs', 'WINMAC_AMBIENT=estimate'),
            Beleg('WINMAC_SHADER_REPLACE', 'crates/winmac-gpu/src/shader_replace.rs', 'WINMAC_SHADER_REPLACE'))),
    Option('draw_distance', 'Draw distance', 'picture', (),
           "How far away the world keeps its detail. 100 % is the game's own setting.",
           (Beleg('WINMAC_DRAW_SCALE', POP, 'pub fn draw_scale'),), Regler(0.2, 1.5, 0.05)),
    Option('pedestrians', 'Pedestrians', 'picture', (),
           "How many people are out. 100 % is the game's own setting. Costs CPU time above all.",
           (Beleg('WINMAC_CROWD_DENSITY', POP, 'WINMAC_CROWD_DENSITY'),), Regler(0.0, 1.5, 0.05)),
    Option('traffic', 'Traffic', 'picture', (),
           "How many cars drive and park. 100 % is the game's own setting. Costs CPU time above all.",
           (Beleg('WINMAC_TRAFFIC_DENSITY', POP, 'WINMAC_TRAFFIC_DENSITY'),), Regler(0.0, 1.5, 0.05)),
    Option('prewarmed', 'Start prewarmed', 'shaders', AN_AUS,
           'The game starts with the shaders and pipelines this Mac has already prepared. There is no switch for it in the '
           'program: every start gets a copy of the shader cache. Off starts with an empty cache and builds everything while you play.',
           (Beleg('', 'crates/winmac-gpu/src/pipeline/library.rs', 'early-pipelines.txt'),
            Beleg('', 'tools/starter/kern/lauf.py', 'def bereiten'))),
    Option('hud', 'Performance display', 'footer', (Wert('off', 'Off'), Wert('apple', 'macOS'), Wert('bridge', 'WinMac')),
           "macOS: Apple's Metal HUD. WinMac: the frame counter of the graphics bridge. It counts real frames, generated ones stand next to them.",
           (Beleg('', 'tools/starter/kern/umgebung.py', 'MTL_HUD_ENABLED'),
            Beleg('WINMAC_METAL_FPS_OVERLAY', BRUECKE, 'WINMAC_METAL_FPS_OVERLAY'))),
    Option('log', 'Session log', 'log', AN_AUS,
           'Records how a session ran. After the game you get one ZIP file to look at or to share. Nothing is sent by itself.',
           (Beleg('', 'tools/starter/kern/protokoll.py', 'def packen'),)),
    Option('log_level', 'Level', 'log',
           (Wert('low', 'Low', 'Settings, errors, FPS and memory once a second. No measurable cost expected.'),
            Wert('medium', 'Medium', 'Also the time of every frame, the cause of frames over 50 ms, audio gaps and clock speeds. Costs up to about 0.1 FPS.'),
            Wert('high', 'High', 'Also CPU time per thread and the last command buffers. May lower the frame rate a little.')),
           'How much a session log records.',
           (Beleg('WINMAC_METAL_HITCH_MS', BRUECKE, 'WINMAC_METAL_HITCH_MS'),
            Beleg('WINMAC_METAL_FRAME_LEVELS', BRUECKE, 'WINMAC_METAL_FRAME_LEVELS'),
            Beleg('WINMAC_AUDIO_WATCH', 'crates/winmac-hle/src/modules/audio_watch.rs', 'WINMAC_AUDIO_WATCH'))),
)
NACH_ID = {o.id: o for o in OPTIONEN}
# Nur das hier macht ein Profil aus. Fassung, Controller, Anzeige und Aufzeichnung sind Sache des Menschen und des Macs:
# Wer einen anderen Controller nimmt, faehrt immer noch "Standard".
IM_PROFIL = ('console', 'output', 'inner', 'fsr4', 'sharpness', 'frame_generation', 'raytracing', 'draw_distance', 'pedestrians', 'traffic')
STILLE_ZWEITNAMEN = {'an': 'on', 'aus': 'off'}      # so ruft die Shader-Werkstatt den Starter noch auf
FRUEHER = {'classic': 'Classic'}                    # bis zum 25.12.2026 gab es eine zweite Fassung, alles unter Rosetta. Alte Logs nennen sie noch

# So lief der Hybrid am 24.12.2026 ab 11:27. Dort lief auch die Aufzeichnung mit. Hier ist sie aus, wie bei jedem, der nur spielen will.
STANDARD = dict(version='hybrid', console='x', controller='dualsense', display='gamemode', output='1080p', inner='1280x720',
                fsr4='on', sharpness='game', frame_generation='off', frame_generation_cleanup='on', raytracing='on', draw_distance=0.7,
                pedestrians=0.5, traffic=0.5, prewarmed='on', hud='apple', log='off', log_level='medium')


def fertig(wahl, grund=STANDARD):
    """Wahl mit allen Optionen und erlaubten Werten; fehlt eine, gilt `grund`. ValueError bei Unbekanntem."""
    aus = dict(grund)
    for name, wert in wahl.items():
        if name not in NACH_ID:
            raise ValueError('There is no such option: ' + str(name))
        aus[name] = wert_lesen(name, wert)
    return aus


def gemerkt(z):
    """Eine Einstellung, die diese oder eine andere Fassung aufgeschrieben hat. Was erst eine neuere dazuschrieb, zaehlt nicht, und statt der Fassung,
    die es nicht mehr gibt, laeuft der Hybrid: Sonst waere die ganze Einstellung weg."""
    z = {k: v for k, v in z.items() if k in NACH_ID}
    return dict(z, version=STANDARD['version']) if z.get('version') in FRUEHER else z


def wert_lesen(name, wert):
    """Ein Wert aus Text oder Zahl, geprueft."""
    o = NACH_ID[name]
    if isinstance(wert, str):
        wert = STILLE_ZWEITNAMEN.get(wert, wert)
        if any(w.id == wert for w in o.werte):
            return wert
    if o.regler and not isinstance(wert, bool):
        try:
            zahl = float(str(wert).replace(',', '.').rstrip('%'))
        except ValueError:
            zahl = None
        if zahl is not None:
            if isinstance(wert, str) and wert.endswith('%') and o.regler.bis <= 2:
                zahl /= 100
            if o.regler.von <= zahl <= o.regler.bis:   # schliesst nan und unendlich aus
                return int(round(zahl)) if o.regler.schritt >= 1 else round(zahl, 2)
        raise ValueError('%s goes from %s to %s.' % (o.titel, zeigen(name, o.regler.von), zeigen(name, o.regler.bis)))
    raise ValueError('%s takes %s.' % (o.titel, ', '.join(w.id for w in o.werte)))


def gilt(id, wahl):
    """Wirkt diese Option bei dieser Wahl ueberhaupt? Das Original stellt fast alles selbst ein."""
    return (wahl['version'] != 'original' or id in ('version', 'console', 'log', 'log_level')) and (
        id != 'log_level' or wahl['log'] == 'on') and (id != 'frame_generation_cleanup' or wahl['frame_generation'] == 'on')


def marke(name, wert, wahl, lage=None):
    """Das kleine graue Wort neben der Option, '' = geprueft."""
    s = stand(name, wert, wahl, lage)[0]
    if name == 'log':       # gemeint ist das Spielen ohne Log, nicht das Log
        return {TESTED: '', OLDER: 'Playing without a log was only tested with an older build.', UNTESTED: 'Playing without a log is untested.'}[s]
    return {TESTED: '', OLDER: 'older build', UNTESTED: 'untested'}[s]


def zeigen(name, wert):
    """Wert so, wie ihn die Oberflaeche und das Terminal schreiben."""
    o = NACH_ID[name]
    for w in o.werte:
        if w.id == wert:
            return w.name
    if name == 'version':
        return FRUEHER.get(wert, str(wert))
    return '%d %%' % round(wert if o.regler.bis > 2 else wert * 100)


def groesse(wahl):
    """(Ausgabe, innen) in Pixeln, so wie hooks.rs sie rechnet. Ueberlaesst man es dem Spiel, sind es zwei Drittel."""
    aus = AUSGABE[wahl['output']]
    if wahl['inner'] == 'game':
        return aus, (round(aus[0] * 2 / 3), round(aus[1] * 2 / 3))
    b, h = wahl['inner'].split('x')
    return aus, (int(b), int(h))


# Zwischenbilder rechnet MetalFX aus Tiefe und Bewegung. Die gibt das Spiel nur einem Skalierer von uns (fidelityfx/spatial.rs)
EIGENER_SKALIERER = 'Otherwise the game uses its own upscaler, and MetalFX gets no motion to work with.'


def sperre(name, wert, wahl, lage=None):
    """Warum dieser Wert hier nicht geht, '' = er geht. `wahl` ist die uebrige Einstellung, `lage` der Mac (kern/lage.py)."""
    s, x1440 = wahl['console'] == 's', wahl['output'] == '1440p' and wahl['console'] == 'x'
    if name == 'output' and wert == '1440p' and s:
        return 'Series S stops at 1080p, the game has no room for more there.'
    if name == 'inner':
        if wert == '1280x720' and x1440:
            return "At 1440p the game renders at 1472 × 828 or at its own choice."
        if wert != '1280x720' and not x1440:
            return 'Only at 1440p with Series X.'
    hier = lage.sperre(name, wert, wahl) if lage else ''
    if (name, wert) == ('frame_generation', 'on') and x1440 and wahl['inner'] == 'game' and not hier:
        return 'At 1440p only when rendered at 1472 × 828. ' + EIGENER_SKALIERER
    return hier


def mitziehen(wunsch, klar, lage=None):
    """Der Wunsch, nachdem jemand `klar` selbst gewaehlt hat. Wer die Ausgabe aendert, meint nicht die innere Groesse von vorher: Sie wird
    zur ersten, die mit der neuen Ausgabe geht."""
    if 'output' not in klar or 'inner' in klar:
        return wunsch
    frei = moeglich('inner', wunsch, lage)
    return dict(wunsch, inner=frei[0]) if frei and wunsch['inner'] not in frei else wunsch


def moeglich(name, wahl, lage=None):
    return [w.id for w in NACH_ID[name].werte if not sperre(name, w.id, wahl, lage)]


# Was von was abhaengt: zuerst die Fassung und die Konsole, dann die Ausgabe, dann die innere Groesse
REIHE = ('version', 'console', 'output', 'inner', 'fsr4', 'frame_generation', 'frame_generation_cleanup', 'raytracing', 'sharpness', 'controller',
         'display', 'prewarmed', 'draw_distance', 'pedestrians', 'traffic', 'hud', 'log', 'log_level')


def angepasst(wahl, lage=None):
    """Die Wahl ohne gesperrte Werte, dazu je Aenderung ein Satz. Gibt es fuer eine Option gar keinen Wert, bleibt sie stehen."""
    wahl, saetze = dict(wahl), []
    for name in REIHE:
        grund = sperre(name, wahl[name], wahl, lage)
        if not grund:
            continue
        frei = [w for w in moeglich(name, wahl, lage) if w != 'original']      # auf das unveraenderte WinMac wechselt nur der Mensch
        if frei:
            alt, wahl[name] = wahl[name], frei[0]
            if name != 'inner':      # ergibt sich aus der Ausgabe, das muss niemand gesagt bekommen
                saetze.append('%s: %s. %s%s' % (NACH_ID[name].titel, zeigen(name, frei[0]), zeigen(name, alt)+': ' if name == 'version' else '', grund))
    return wahl, saetze


def fehler(wahl, lage=None):
    """Alle gesperrten Werte der Wahl mit Grund."""
    return [('HybridMac cannot start here. ' if n == 'version' else '%s "%s" does not work here. ' % (NACH_ID[n].titel, zeigen(n, wahl[n])))+g for n in REIHE
            for g in [sperre(n, wahl[n], wahl, lage)] if g]


def stand(name, wert, wahl, lage=None):
    """(tested | older | untested, Satz dazu) fuer diesen Wert in dieser Einstellung, mit `lage` auch auf diesem Mac."""
    if name == 'version' and wert != 'original' and lage is not None and lage.ungeprueft():
        return UNTESTED, lage.ungeprueft()
    neues_wine = lage is not None and lage.orte.hybrid.eigenes_wine and not EIGENES_WINE_GEFAHREN
    if (name, wert) == ('version', 'hybrid') and neues_wine:
        return UNTESTED, ('With the Wine that Setup builds the game ran in more than 40 test drives on 25 Dec 2026, up to five minutes each, but full screen '
                          'with Game Mode, sound and a real controller for only a few minutes. All longer test drives used the Wine out of CrossOver Preview.')
    s = wahl['console'] == 's'
    if name == 'version' and wert == 'original':
        return UNTESTED, 'Runs as its author published it, only without generated frames. We have not tested it from this starter.'
    if name == 'console' and wert == 's' or name == 'inner' and s and wert == '1280x720':
        return TESTED, ''
    ohne = lage is not None and not s and not lage.notizen        # dann nimmt das Spiel seinen eigenen Skalierer (lage.py, notizen)
    if name == 'output' and wert == '1440p' and wahl['inner'] == 'game':
        return UNTESTED, 'Every run with 1440p rendered at 1472 × 828, none at the size the game picks.'
    if name == 'output' and wert == '1440p' or name == 'inner' and wert == '1472x828':
        return UNTESTED, '20 test runs on 22 and 23 Dec 2026 with an older build that ran through Rosetta, none with this one.'
    if name == 'inner' and wert == 'game':
        return UNTESTED, 'Never run. The game probably uses its own upscaler then instead of FSR 4.'
    if name == 'fsr4' and wert == 'on' and not s and lage is not None and lage.orte.geholte_notizen and not GEHOLTE_NOTIZEN_GEFAHREN:
        return UNTESTED, 'Every run with FSR 4 used title notes of our own. With the ones from Setup it has not been run yet.'
    if name == 'fsr4' and wert == 'off':
        return UNTESTED, ('The game uses its own upscaler here, not MetalFX: with Series X that needs title notes, which Setup can get. '
                          'Every run used FSR 4.' if ohne else 'Every run used FSR 4. MetalFX was only the fallback so far.')
    if name == 'sharpness' and wert != 'game' and ohne:
        return UNTESTED, "It does nothing here: it sharpens after FSR 4 and MetalFX, and the game uses its own upscaler."
    if name == 'sharpness' and wert != 'game':
        return UNTESTED, 'The switch is in the source, nobody has used it yet.'
    if (name, wert) == ('frame_generation', 'on') and s:
        return UNTESTED, 'It was only driven with Series X.'
    if (name, wert) == ('frame_generation_cleanup', 'off'):
        return UNTESTED, 'Nobody has turned it off yet.'
    if name == 'raytracing' and wert == 'off':
        return UNTESTED, ('Every run used ray tracing. Some shaders are only needed without it. If they are not prepared yet, the game '
                          'builds them while you play.')
    if name == 'draw_distance' and wert != 0.7:
        return UNTESTED, 'Every run used 70 %.'
    if name in ('pedestrians', 'traffic') and wert != 0.5:
        if wert == 1.0:
            return OLDER, 'Run at 100 % on 24 and 25 Dec 2026 with an older build, with this one only at 50 %.'
        return UNTESTED, 'Only 50 % and 100 % were run.'
    if name == 'prewarmed' and wert == 'off':
        return UNTESTED, 'Every run started with a prepared cache.'
    if name == 'controller' and wert == 'xbox' and neues_wine:
        return UNTESTED, "It goes through Apple's GameController here. That was tried with an artificial controller only, not with a real one yet."
    if name == 'controller' and wert == 'keyboard':
        return UNTESTED, 'Used in short test runs so far.'
    if name == 'controller' and wert != 'dualsense':
        return UNTESTED, 'Only the first choice was used so far, with a DualSense.'
    if name == 'display' and wert == 'fullscreen':
        return UNTESTED, 'Full screen always ran with Game Mode so far.'
    if name == 'display' and wert == 'window':
        return UNTESTED, 'Only in short test drives so far.'
    if name in ('controller', 'display') and neues_wine:
        return UNTESTED, 'In use for only a few minutes with the Wine that Setup builds.'
    if name == 'hud' and wert == 'bridge':
        return UNTESTED, 'The switch is in the source, nobody has used it yet.'
    if name == 'log' and wert == 'off':
        return UNTESTED, 'Runs without recording were on 22 Dec 2026, none with this build.'
    if name == 'log_level' and wert == 'low':
        return UNTESTED, 'The test drives recorded with Medium or High.'
    return TESTED, ''
