# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Was man im Starter einstellen kann: jede Option mit ihrem echten Schalter und der Stelle im Quelltext, dazu, was
davon wirklich schon gefahren wurde und was sich ausschliesst. Die Profile stehen in profiles.json (profile.py).

Ein Schalter steht hier nur, wenn unser Programm oder die Bruecke ihn liest (pruefen/test_belege.py sucht jede Stelle).
"tested" heisst: so lief das Spiel am 24.12.2026 auf einem M5 Pro mit genau diesem Stand. Rechnen und Lesen zaehlt nicht.
Alles, was ein Mensch zu sehen bekommt, ist Englisch."""
from typing import NamedTuple, Optional, Tuple

TESTED, OLDER, UNTESTED = 'tested', 'older', 'untested'
KLEINSTES_BILD = (1280, 720)     # innen nie kleiner, ausser jemand waehlt eine aus KLEINE
KLEINE = ('960x544', '992x560', '1120x624')      # 50, 52 und 58 % je Seite. Nur mit Series S bei 1080p, so lief es im Original. Dieselbe Regel steht in hooks.rs, render_at_on
GEHOLTE_NOTIZEN_GEFAHREN = True       # lief FSR 4 bei Series X schon mit den Angaben zum Spiel, die Setup holt? Ja, am 25.12.2026 auf einem M5 Pro
EIGENES_WINE_GEFAHREN = False    # ist das ARM64-Wine, das Setup selbst baut, im Spiel so gut geprueft wie das aus CrossOver? Bis dahin sagt es der Starter dazu
AUSGABE = {'1080p': (1920, 1080), '1440p': (2560, 1440), '4k': (3840, 2160)}
INNEN = {'%dx%d' % p: p for p in ((960, 544), (992, 560), (1120, 624), (1280, 720), (1472, 828), (1664, 936), (1920, 1080), (2560, 1440))}      # dieselbe Liste wie in hooks.rs, render_at
VORGABE_INNEN = {'1080p': '1280x720', '1440p': '1472x828', '4k': '1472x828'}      # solange niemand eine andere waehlt. Bei 4K die billigste
REDSTONE_GEFAHREN = ('1080p', '1280x720')     # nur so lief AMD Redstone im Spiel, darum empfehlen wir es nur dort. Rechnen kann es jede Ausgabe aus jeder Groesse, die hier steht
REDSTONE_ZEIT = {'1080p': '2.0', '1440p': '3.2', '4k': '6.5'}      # ms je gemachtem Bild, gemessen am 28.12.2026 auf einem M5 Pro mit gemalten Bildern, ohne Spiel
ALTE_PAARE = {('1080p', '1280x720'), ('1440p', '1472x828')}      # laufen Schalter fuer Schalter wie in unseren Fahrten, alle anderen ueber WINMAC_RENDER_AT
ALTES_PAAR_S = {('1080p', '1280x720')}     # dasselbe fuer Series S: Dort ist es die Groesse, die das Spiel selbst nimmt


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
           (Wert('hybrid', 'Hybrid', 'Wine and the graphics bridge run natively.'),
            Wert('original', 'Original', 'WinMac by its author, unchanged.')),
           'Which build of WinMac runs the game. With Hybrid only the game and WinMac itself are translated. Original uses its own settings, and generated '
           'frames are off.',
           (Beleg('', 'tools/starter/kern/orte.py', 'class Fassung'),)),
    Option('console', 'Console', 'game', (Wert('x', 'Series X'), Wert('s', 'Series S')),
           'The console the game believes it runs on. Series S shows less detail and needs less memory.',
           (Beleg('', 'apps/winmac/src/main.rs', 'console: Console'),
            Beleg('WINMAC_HUD_1080P', 'crates/winmac-loader/src/resolution.rs', 'pub fn hud_1080p_wanted'),
            Beleg('WINMAC_PRESENT_COMPOSITE', 'crates/winmac-gpu/src/queue.rs', 'WINMAC_PRESENT_COMPOSITE=1'))),
    Option('controller', 'Controller', 'game',
           (Wert('dualsense', 'Controller', 'Best choice: DualSense, DualShock 4, Xbox and more. Only a DualSense is tested. The keyboard works too.'),
            Wert('xbox', 'Controller (backup)', 'Only if yours does not work with the first choice: it goes the long way through Wine. The keyboard works beside it.'),
            Wert('keyboard', 'Keyboard and mouse', 'Click into the game once, then the mouse moves the camera. In a car press G, '
                 'then W is gas and S brakes. The guide lists all keys.')),
           'What you play with. "Keyboard and mouse" ignores connected controllers. With the keys press G in a car: then W is gas and S brakes.',
           (Beleg('WINMAC_CONTROLLER', PADWAHL, 'fn choice_from'),
            Beleg('WINMAC_NATIVE_PADS', PADWAHL, 'fn pads_from'),
            Beleg('WINMAC_HOST_PADS', PAD, 'fn host_pads'),
            Beleg('WINMAC_ONE_PAD', 'crates/winmac-hle/src/modules/gameinput_mac.rs', 'fn one_pad_from_env'),
            Beleg('WINMAC_PAD_RESCUE', PADWAHL, 'fn rescue_on'),
            Beleg('WINMAC_HOST_KEYS', PAD, 'WINMAC_HOST_KEYS'))),
    Option('mouse', 'Mouse beside the controller', 'game', AN_AUS,
           'With a controller the mouse and the trackpad move the camera too. Off, a bump of the table changes nothing in the game. The keys go on working, and '
           '"Keyboard and mouse" always has the mouse.',
           (Beleg('WINMAC_MOUSE_PAD', PAD, 'fn mouse_plays_says'),)),
    Option('input_guide', 'Button guide', 'game', AN_AUS,
           "A small strip in the game: which of your keys, or which sign on a DualSense, is which of the game's eight buttons. F9 hides or shows it.",
           (Beleg('WINMAC_INPUT_GUIDE', 'crates/winmac-hle/src/modules/gameinput_guide.rs', 'fn from_env'),)),
    Option('button_symbols', 'Button symbols', 'game',
           (Wert('auto', 'Automatic'), Wert('playstation', 'PlayStation'), Wert('keyboard', 'Keyboard'), Wert('xbox', 'Xbox')),
           "What the game's own hints show. Automatic goes by what you play with when the game starts: keys for keyboard and mouse, PlayStation for a DualSense "
           'or DualShock 4, otherwise Xbox.',
           (Beleg('WINMAC_PROMPTS', 'apps/winmac/src/prompts.rs', 'fn style_from'),)),
    Option('first_person', 'First person', 'game', AN_AUS,
           "The game's own first-person view. While you play F7 switches it, and on a controller L1, R1 and the D-pad down together (LB and RB on an Xbox one).",
           (Beleg('WINMAC_FIRST_PERSON', 'apps/winmac/src/hooks.rs', 'pub fn first_person'),
            Beleg('WINMAC_FIRST_PERSON_EXPLICIT', 'crates/winmac-hle/src/settings.rs', 'fn launch_pick'))),
    Option('display', 'Screen', 'game',
           (Wert('gamemode', 'Full screen, Game Mode'), Wert('fullscreen', 'Full screen'), Wert('window', 'Window')),
           'macOS turns Game Mode on by itself when the game starts from an app, fills the screen and is in front. '
           'There is no switch for it in the program.',
           (Beleg('WINMAC_FULLSCREEN', 'crates/winmac-hle/src/modules/lifecycle.rs', 'WINMAC_FULLSCREEN'),
            Beleg('', 'tools/starter/kern/orte.py', 'def programm'))),
    Option('output', 'Output', 'picture',
           (Wert('1080p', '1080p'), Wert('1440p', '1440p'), Wert('4k', '4K', 'Only a 4K screen shows all of it. Every frame takes longer.')),
           'The size of the finished picture. A larger one costs time, and you never see more than your screen shows. MetalFX already stretches a 1080p or '
           '1440p picture to a 4K screen.',
           (Beleg('WINMAC_OUTPUT', 'crates/winmac-loader/src/resolution.rs', 'pub const SWITCH: &str = "WINMAC_OUTPUT"'),)),
    Option('inner', 'Rendered at', 'picture',
           (*(Wert(n, '%d × %d' % p) for n, p in INNEN.items()), Wert('game', "The game's choice")),
           'The size the game renders at before upscaling, never above the output. Below 1280 × 720 only with Series S at 1080p: that looks softer. The size of the output itself is native: nothing is '
           'scaled up, and FSR 4 or MetalFX only smooths the edges. More pixels show more and cost time: 1920 × 1080 has 2.25 times as many as 1280 × 720, and '
           "2560 × 1440 has 4 times as many. That is the game's own largest size, native 4K makes it quit while it loads. Its own choice is two thirds of the output.",
           (Beleg('WINMAC_RENDER_AT', HOOKS, 'fn render_at'),
            Beleg('WINMAC_UPSCALER_MODE', HOOKS, 'fn render_dimensions'),
            Beleg('WINMAC_SERIES_X_TEMPORAL', HOOKS, 'fn series_x_temporal_scale'),
            Beleg('WINMAC_TEST_SERIES_X_1440', HOOKS, 'WINMAC_TEST_SERIES_X_1440'))),
    Option('fsr4', 'FSR 4', 'picture', AN_AUS,
           "Upscaling with FSR 4.1.2. It needs AMD's runtime, which may not be part of this project. On a chip before the M5 it takes the graphics chip "
           "longer. Off uses Apple's MetalFX instead. With Series X both also need title notes, numbers from the game that Setup can get: without them "
           "the game uses its own upscaler.",
           (Beleg('WINMAC_FSR4', BRUECKE, 'static int fsr4_requested'),
            Beleg('WINMAC_FIDELITYFX_METALFX', 'crates/winmac-hle/src/modules/fidelityfx.rs', 'WINMAC_FIDELITYFX_METALFX'))),
    Option('sharpness', 'Sharpness', 'picture', (Wert('game', "The game's choice"),),
           'Sharpening after upscaling, with FSR 4 and with MetalFX. Any value above 0 adds a pass over the whole picture.',
           (Beleg('WINMAC_METALFX_SHARPNESS', BRUECKE, 'WINMAC_METALFX_SHARPNESS'),), Regler(0, 100, 5)),
    Option('frame_rate', 'Frame rate', 'picture', (Wert('30', '30'), Wert('40', '40'), Wert('60', '60'), Wert('max', 'No limit')),
           'The game asks for 30. A higher limit makes nothing faster, that depends on your Mac. Menus and the first minute in the world stay at 30. 40 is '
           'only even at 120 Hz.',
           (Beleg('WINMAC_FRAME_HZ', 'crates/winmac-gpu/src/frame.rs', 'WINMAC_FRAME_HZ'),)),
    Option('frame_generation', 'Frame generation', 'picture',
           (Wert('off', 'Off'), Wert('on', 'Apple MetalFX'), Wert('redstone', 'AMD Redstone')),        # 'on' ist MetalFX: So heisst es, seit es nur das gab
           'Adds a picture between every two real ones. That costs graphics time and a little input delay, the game gets no faster, and fast pans can show '
           'streaks. F10 switches it.',
           (Beleg('WINMAC_METALFX_FG', BRUECKE, 'static void mfx_fg_init_once'),
            Beleg('WINMAC_METALFX_FG_EXPLICIT', 'crates/winmac-hle/src/settings.rs', 'fn launch_pick'),
            Beleg('WINMAC_METALFX_FG_CLEAN', BRUECKE, 'static int fg_clean(void)'),
            Beleg('WINMAC_REDSTONE_FG', 'tools/metal/bridge/redstone-glue.h', 'WINMAC_REDSTONE_FG'),
            Beleg('WINMAC_REDSTONE_ROOT', 'tools/metal/bridge/redstone-glue.h', 'WINMAC_REDSTONE_ROOT'))),
    Option('frame_rate_shown', 'Limit with frame generation', 'picture',
           (Wert('max', 'None'), *(Wert(n, n) for n in ('30', '40', '50', '60', '70', '80', '100', '120'))),
           'The most frames per second with frame generation, real and generated ones together. Half of them are real. The frame rate still counts.',
           (Beleg('WINMAC_FRAME_HZ_SHOWN', 'crates/winmac-gpu/src/frame.rs', 'fn shown() -> Option<Duration>'),
            Beleg('', BRUECKE, 'getenv("WINMAC_FRAME_HZ_SHOWN")'))),
    Option('anti_lag', 'Anti-lag', 'picture', AN_AUS,
           'What you press is on the screen sooner: the game reads your controller or keys as late as it can without the graphics chip having to wait. Leave it on. It '
           'helps with and without frame generation.',
           (Beleg('WINMAC_ANTI_LAG', 'tools/metal/bridge/anti-lag-glue.h', 'static int al_mode(void)'),
            Beleg('WINMAC_ANTI_LAG_EXPLICIT', 'crates/winmac-hle/src/settings.rs', 'fn launch_pick'),
            Beleg('', 'crates/winmac-gpu/src/lib.rs', 'pub fn input_fresh() -> bool'))),
    Option('hdr', 'HDR', 'picture', AN_AUS,
           'For HDR screens. Set it up in the game: Settings, Display, HDR.',
           (Beleg('WINMAC_HDR', 'crates/winmac-gpu/src/hdr.rs', 'crate::switch::on("WINMAC_HDR")'),
            Beleg('WINMAC_HDR_FG', 'tools/metal/bridge/hdr-fg.h', 'WINMAC_HDR_FG'),
            Beleg('WINMAC_HDR_LOOK', 'tools/metal/bridge/hdr.h', 'getenv("WINMAC_HDR_LOOK")'),
            Beleg('WINMAC_HDR_HINT', 'crates/winmac-gpu/src/hdr.rs', 'crate::switch::on("WINMAC_HDR_HINT")'),
            Beleg('', 'tools/metal/bridge/hdr.h', 'static int hdr_ask'))),
    Option('raytracing', 'Ray tracing', 'picture', AN_AUS,
           'Real light and reflections, from M3 on.',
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
    # Nimmt die Grenzpruefung aus den Shadern. Erst ohne sie wirken WINMAC_M5_WIDE_WINDOW, _ADDR_WIDE_V2, _RAW_COALESCE_V2 und _GATHER_OPT ganz
    Option('m5_shaders', 'M3/M4 Experimental Shader Speedup', 'shaders', AN_AUS,
           'Recommended for M3 and M4, but tested only once, on an M4 Max. It leaves safety checks out of the shaders and turns on four speedups, as on an M5. '
           'The picture can be wrong, and the game can close. At worst the graphics chip hangs and the Mac has to be restarted. Then this turns itself off. '
           'Set the session log to Medium and take a screenshot of anything that looks wrong. '
           'Click "Make native" once after you turn it on.',
           (Beleg('WINMAC_METAL_BOUNDS', BRUECKE, 'getenv("WINMAC_METAL_BOUNDS")'),
            Beleg('WINMAC_METAL_BOUNDS', 'crates/winmac-gpu/src/mac_switches.rs', 'fn metal_bounds_off_for_family'))),
    Option('hud', 'Performance display', 'footer', (Wert('off', 'Off'), Wert('apple', 'macOS'), Wert('bridge', 'WinMac')),
           "macOS: Apple's Metal HUD. WinMac: the frame counter of the graphics bridge. It counts real frames, generated ones stand next to them.",
           (Beleg('', 'tools/starter/kern/umgebung.py', 'MTL_HUD_ENABLED'),
            Beleg('WINMAC_METAL_FPS_OVERLAY', BRUECKE, 'WINMAC_METAL_FPS_OVERLAY'))),
    Option('log', 'Session log', 'log', AN_AUS,
           'Records how a session ran. After the game you get one ZIP file to look at, or to share with one click. Nothing is sent by itself. It is deleted after 72 hours.',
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
# Nur das hier macht ein Profil aus. Fassung, Controller, Anzeige, Zwischenbilder und Aufzeichnung sind Sache des Menschen und des Macs:
# Wer einen anderen Controller nimmt, faehrt immer noch "Standard".
IM_PROFIL = ('console', 'output', 'inner', 'fsr4', 'sharpness', 'frame_rate', 'raytracing', 'draw_distance', 'pedestrians', 'traffic')
STILLE_ZWEITNAMEN = {'an': 'on', 'aus': 'off', '4K': '4k'}      # so ruft die Shader-Werkstatt den Starter noch auf, und so schreibt man 4K
# Was es nicht mehr gibt und alte Logs noch nennen: eine zweite Fassung, alles unter Rosetta (bis zum 25.12.2026), und einen Schalter der Zwischenbilder, der jetzt immer an ist
FRUEHER = {('version', 'classic'): 'Classic'}
FRUEHERE_OPTIONEN = {'frame_generation_cleanup': Option('frame_generation_cleanup', 'FG motion clean-up', 'picture', AN_AUS, '', ())}

# So lief der Hybrid am 24.12.2026 ab 11:27, auch die Aufzeichnung lief dort mit. Bis zum 26.12.2026 war sie hier trotzdem aus. Jetzt ist sie an: Geht etwas
# schief, gibt es das Log schon, und niemand muss den Fehler noch einmal herbeispielen. Wer eine Fassung von vorher hat, kommt einmal darauf (umstieg.py)
STANDARD = dict(version='hybrid', console='x', controller='dualsense', mouse='on', input_guide='off', button_symbols='auto', first_person='off', display='gamemode', output='1080p', inner='1280x720',
                fsr4='on', sharpness='game', frame_rate='30', frame_generation='off', frame_rate_shown='max', anti_lag='on', hdr='on', raytracing='on', draw_distance=0.7, pedestrians=0.5,
                traffic=0.5, prewarmed='on', m5_shaders='off', hud='apple', log='on', log_level='medium')


def fertig(wahl, grund=STANDARD):
    """Wahl mit allen Optionen und erlaubten Werten; fehlt eine, gilt `grund`. ValueError bei Unbekanntem."""
    aus = dict(grund)
    for name, wert in wahl.items():
        if name not in NACH_ID:
            raise ValueError('There is no such option: ' + str(name))
        aus[name] = wert_lesen(name, wert)
    return aus


def gemerkt(z):
    """Eine Einstellung, die diese oder eine andere Fassung aufgeschrieben hat. Eine Option oder ein Wert, den es hier nicht gibt (von einer neueren, oder FRUEHER
    und FRUEHERE_OPTIONEN), kostet nur sich selbst: Dort gilt STANDARD. Sonst waere die ganze Einstellung weg."""
    aus = {}
    for name, wert in z.items():
        if name in NACH_ID:
            try:
                aus[name] = wert_lesen(name, wert)
            except ValueError:
                pass
    return aus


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
    return ((wahl['version'] != 'original' or id in ('version', 'console', 'log', 'log_level')) and (id != 'log_level' or wahl['log'] == 'on') and
            (id != 'frame_rate_shown' or wahl['frame_generation'] != 'off') and (id != 'mouse' or wahl['controller'] != 'keyboard'))


def marke(name, wert, wahl, lage=None):
    """Das kleine graue Wort neben der Option, '' = geprueft."""
    s = stand(name, wert, wahl, lage)[0]
    if name == 'log':       # gemeint ist das Spielen ohne Log, nicht das Log
        return {TESTED: '', OLDER: 'Playing without a log was only tested with an older build.', UNTESTED: 'Playing without a log is untested.'}[s]
    return {TESTED: '', OLDER: 'older build', UNTESTED: 'untested'}[s]


def gibt_es(id, familie):
    """Gibt es diese Option auf einem Chip dieser GPU-Familie ueberhaupt? "M3/M4 Experimental Shader Speedup" nur auf M3 und M4 (Apple9): Ein M5 laeuft immer so, und fuer M1
    und M2 spricht nichts dafuer."""
    return id != 'm5_shaders' or familie == 1009


def zeigen(name, wert):
    """Wert so, wie ihn die Oberflaeche und das Terminal schreiben."""
    o = NACH_ID.get(name) or FRUEHERE_OPTIONEN[name]
    for w in o.werte:
        if w.id == wert:
            return w.name
    if not o.regler:
        return FRUEHER.get((name, wert), str(wert))
    return '%d %%' % round(wert if o.regler.bis > 2 else wert * 100)


def zeilen(wahl):
    """[(Titel, Wert)] fuer das Protokoll. Eines von frueher nennt auch, was es nicht mehr gibt."""
    return [(x.titel, zeigen(n, w)) for n, w in wahl.items() for x in [NACH_ID.get(n) or FRUEHERE_OPTIONEN.get(n)] if x]


def wertname(name, w, wahl):
    """So heisst ein Wert in der Auswahl. Dort steht auch, welche innere Groesse genau die der Ausgabe ist."""
    return w.name+(', native' if name == 'inner' and INNEN.get(w.id) == AUSGABE[wahl['output']] else '')


def groesse(wahl):
    """(Ausgabe, innen) in Pixeln, so wie hooks.rs sie rechnet. Ueberlaesst man es dem Spiel, sind es zwei Drittel."""
    aus = AUSGABE[wahl['output']]
    return aus, (round(aus[0] * 2 / 3), round(aus[1] * 2 / 3)) if wahl['inner'] == 'game' else INNEN[wahl['inner']]


def paar(aussen, innen):
    """Geht `innen` mit dieser Ausgabe (beides in Pixeln)? Dieselbe Regel wie render_at in hooks.rs: nie groesser als die Ausgabe und je Seite weniger als
    dreifach vergroessert. Darueber braucht FSR 4 Gewichte, die es hier nicht gibt."""
    return all(i <= a < 3*i for a, i in zip(aussen, innen))


def neue_groesse(wahl):
    """Braucht dieses Paar aus Ausgabe und innerer Groesse den Schalter WINMAC_RENDER_AT?"""
    return wahl['inner'] != 'game' and (wahl['output'], wahl['inner']) not in (ALTES_PAAR_S if wahl['console'] == 's' else ALTE_PAARE)


def echte_bilder(wahl):
    """Wie viele Bilder je Sekunde das Spiel selbst hoechstens zeichnet, None = keine Grenze. Mit Zwischenbildern zaehlt auch die Grenze fuer beide zusammen: Die
    Haelfte davon ist echt. Ein Log von frueher kennt nicht jede Einstellung."""
    takt, beide = str(wahl.get('frame_rate', '30')), str(wahl.get('frame_rate_shown', 'max'))
    grenzen = [int(takt)] if takt.isdigit() else []
    if beide.isdigit() and wahl.get('frame_generation', 'off') != 'off':
        grenzen.append(int(beide)//2)
    return min(grenzen, default=None)


# Zwischenbilder entstehen aus Tiefe und Bewegung. Die gibt das Spiel nur einem Skalierer von uns (fidelityfx/spatial.rs)
EIGENER_SKALIERER = 'Otherwise the game uses its own upscaler, and frame generation gets no motion to work with.'


def sperre(name, wert, wahl, lage=None):
    """Warum dieser Wert hier nicht geht, '' = er geht. `wahl` ist die uebrige Einstellung, `lage` der Mac (kern/lage.py)."""
    s, aus = wahl['console'] == 's', AUSGABE[wahl['output']]
    if name == 'inner':
        if wert == 'game' and wahl['output'] == '1080p':
            return 'At 1080p the game chooses 1280 × 720 anyway.'
        if wert in KLEINE and not (s and wahl['output'] == '1080p'):
            return 'Only with Series S at 1080p.'
        if wert != 'game' and not paar(aus, INNEN[wert]):
            return 'Larger than the output.' if INNEN[wert] > aus else 'Too small for 4K.'
    hier = lage.sperre(name, wert, wahl) if lage else ''
    if name == 'frame_generation' and wert != 'off' and not hier:
        if wert == 'redstone' and wahl['fsr4'] != 'on':
            return 'Only with FSR 4.'
        if wert == 'on' and wahl['output'] == '4k':
            return 'Not at 4K: it works on the finished picture, and that would take too long there.'
        if not s and wahl['output'] != '1080p' and wahl['inner'] == 'game':
            return 'Not with the size the game chooses. ' + EIGENER_SKALIERER
    if name == 'frame_rate_shown' and wert != 'max' and wahl['frame_generation'] != 'off' and wahl['frame_rate'] != 'max' and not hier:
        meist = 2*int(wahl['frame_rate'])          # zu jedem echten Bild eines dazu
        return 'A frame rate of %s gives %d at most.' % (wahl['frame_rate'], meist) if int(wert) > meist else ''
    return hier


def mitziehen(wunsch, klar, lage=None, vorher=None):
    """Der Wunsch, nachdem jemand `klar` selbst gewaehlt hat, `vorher` ist der davor. Wer die Ausgabe aendert, meint nicht die innere Groesse von vorher: Sie
    wird zur Vorgabe der neuen Ausgabe. Wer nur dieselbe noch einmal nennt, behaelt seine.

    Gilt auf diesem Mac statt der gewuenschten Konsole die andere, dann mit ihrer eigenen Groesse (angepasst). Wer dort eine Groesse waehlt, meint sie fuer die, die
    er sieht: Von da an ist das der Wunsch, sonst spraenge jede Groesse gleich wieder zurueck."""
    if vorher and 'console' not in klar and {'output', 'inner'} & set(klar) and sperre('console', wunsch['console'], wunsch, lage):
        hier = angepasst(vorher, lage)[0]
        wunsch, vorher = (dict(w, **{n: hier[n] for n in ('console', 'output', 'inner') if w is vorher or n not in klar}) for w in (wunsch, vorher))
    if 'output' not in klar or 'inner' in klar:
        return wunsch
    frei = moeglich('inner', wunsch, lage)
    if not frei or vorher and vorher['output'] == wunsch['output'] and wunsch['inner'] in frei:
        return wunsch
    return dict(wunsch, inner=ersatz('inner', frei, wunsch))


def ersatz(name, frei, wahl):
    """Welcher der freien Werte statt eines gesperrten gilt: der erste, bei der inneren Groesse die Vorgabe zur Ausgabe, statt AMDs Zwischenbildern die von MetalFX"""
    if name == 'frame_generation' and 'on' in frei:
        return 'on'
    return VORGABE_INNEN[wahl['output']] if name == 'inner' and VORGABE_INNEN[wahl['output']] in frei else frei[0]


def moeglich(name, wahl, lage=None):
    return [w.id for w in NACH_ID[name].werte if not sperre(name, w.id, wahl, lage)]


# Was von was abhaengt: zuerst die Fassung und die Konsole, dann die Ausgabe, dann die innere Groesse
REIHE = ('version', 'console', 'output', 'inner', 'fsr4', 'frame_rate', 'frame_generation', 'frame_rate_shown', 'anti_lag', 'hdr', 'raytracing', 'sharpness', 'controller', 'mouse', 'input_guide', 'button_symbols',
         'first_person', 'display', 'prewarmed', 'm5_shaders', 'draw_distance', 'pedestrians', 'traffic', 'hud', 'log', 'log_level')


def angepasst(wahl, lage=None):
    """Die Wahl ohne gesperrte Werte, dazu je Aenderung ein Satz. Gibt es fuer eine Option gar keinen Wert, bleibt sie stehen."""
    wahl, saetze = dict(wahl), []
    for name in REIHE:
        grund = sperre(name, wahl[name], wahl, lage)
        if not grund:
            continue
        frei = [w for w in moeglich(name, wahl, lage) if w != 'original']      # auf das unveraenderte WinMac wechselt nur der Mensch
        if frei:
            alt, wahl[name] = wahl[name], ersatz(name, frei, wahl)
            if (name, wahl[name]) == ('console', 's'):      # die Groessen waren fuer die andere gemeint und kosten auch hier Zeit
                wahl.update(output='1080p', inner=VORGABE_INNEN['1080p'])
            if name != 'inner':      # ergibt sich aus der Ausgabe, das muss niemand gesagt bekommen
                titel, neu = NACH_ID[name].titel, zeigen(name, wahl[name])      # beim Controller heissen beide gleich, dann sagt der Satz, was nicht geht
                saetze.append('%s: %s. %s%s' % (titel, neu if neu != titel else 'not "%s"' % zeigen(name, alt), zeigen(name, alt)+': ' if name == 'version' else '', grund))
    return wahl, saetze


def fehler(wahl, lage=None):
    """Alle gesperrten Werte der Wahl mit Grund."""
    return [('HybridMac cannot start here. ' if n == 'version' else '%s "%s" does not work here. ' % (NACH_ID[n].titel, zeigen(n, wahl[n])))+g for n in REIHE
            for g in [sperre(n, wahl[n], wahl, lage)] if g]


# Bilder je Sekunde je Konsole und Paar aus Ausgabe und innerer Groesse: kurze Fahrten am 25.12.2026 (Series S am 27.12.) auf einem M5 Pro mit 16 GPU-Kernen,
# FSR 4, Strahlen, die Figur stand still in der Stadt. Niemand hat dabei auf einen Schirm gesehen, die Bilder wurden danach angesehen
PROBEN = dict(x={('1080p', '1472x828'): 29, ('1080p', '1920x1080'): 24, ('1440p', '1280x720'): 30, ('1440p', '2560x1440'): 17,
                 ('4k', '1472x828'): 24, ('4k', '1920x1080'): 20, ('4k', '2560x1440'): 15},
              s={('1440p', '1472x828'): 28, ('4k', '1472x828'): 25, ('4k', '2560x1440'): 13})


def probe(wahl):
    """Wie viele Bilder je Sekunde es mit diesen Groessen waren, oder None, wo es keine solche Fahrt gab."""
    return PROBEN[wahl['console']].get((wahl['output'], wahl['inner'])) if (wahl['fsr4'], wahl['raytracing']) == ('on', 'on') else None


def probiert(wahl):
    bilder, zwei = probe(wahl), '%s rendered at %s' % (zeigen('output', wahl['output']), 'the size the game picks' if wahl['inner'] == 'game' else zeigen('inner', wahl['inner']))
    if not bilder and (wahl['output'], wahl['inner']) in PROBEN[wahl['console']]:
        return '%s ran only with FSR 4 and ray tracing so far.' % zwei
    return ('%s ran for about a minute only, standing still, with about %d frames per second on an M5 Pro.' % (zwei, bilder) if bilder else 'Nobody has run %s yet.' % zwei)


NIE_SO_GESPIELT = 'Nobody has played with it at this size yet.'


def stand(name, wert, wahl, lage=None):
    """(tested | older | untested, Satz dazu) fuer diesen Wert in dieser Einstellung, mit `lage` auch auf diesem Mac."""
    if (name, wert) == ('input_guide', 'on'):
        return UNTESTED, 'Try F9 to hide the guide. The guide still needs a test in the game.'
    if (name, wert) == ('mouse', 'off'):
        return UNTESTED, 'Nobody has played with it yet.'
    if (name, wert) == ('first_person', 'on'):
        return UNTESTED, 'Tried in the game for some seconds only, on foot and in a car.'
    if name == 'version' and wert != 'original' and lage is not None and lage.ungeprueft():
        return UNTESTED, lage.ungeprueft()
    neues_wine = lage is not None and lage.orte.hybrid.eigenes_wine and not EIGENES_WINE_GEFAHREN
    if (name, wert) == ('version', 'hybrid') and neues_wine:
        return UNTESTED, ('With the Wine that Setup builds the game ran in more than 40 test drives on 25 Dec 2026, up to five minutes each, but full screen '
                          'with Game Mode, sound and a real controller for only a few minutes.')
    s = wahl['console'] == 's'
    if name == 'version' and wert == 'original':
        return UNTESTED, 'Runs as its author published it, only without generated frames. We have not tested it from this starter.'
    if name == 'console' and wert == 's' or name == 'inner' and s and (wahl['output'], wert) in ALTES_PAAR_S:
        return TESTED, ''
    ohne = lage is not None and not s and not lage.notizen        # dann nimmt das Spiel seinen eigenen Skalierer (lage.py, notizen)
    if name in ('output', 'inner'):
        neu = dict(wahl, **{name: wert})
        if name == 'output' and neu['inner'] not in moeglich('inner', neu):      # so kaeme sie dann mit (mitziehen)
            neu['inner'] = VORGABE_INNEN[wert]
        if neu['output'] == '4k' or neue_groesse(neu):
            return UNTESTED, probiert(neu)
    if name == 'frame_rate' and wert != '30':
        return UNTESTED, ('Without a limit it ran for a few minutes only, standing still, and the clock of the game kept its pace. ' if wert == 'max' else
                          'This limit has not run yet. ')+(
            'Nobody has driven a car with more than 30 frames per second yet.')
    if name == 'output' and wert == '1440p' and wahl['inner'] == 'game':
        return UNTESTED, probiert(wahl)
    if name == 'output' and wert == '1440p' or name == 'inner' and wert == '1472x828':
        return UNTESTED, '20 test runs on 22 and 23 Dec 2026 with an older build that ran through Rosetta, none with this one.'
    if name == 'inner' and wert == 'game':
        return UNTESTED, probiert(dict(wahl, inner=wert)) if s else 'Never run. The game probably uses its own upscaler then instead of FSR 4.'
    if name == 'fsr4' and wert == 'on' and lage is not None and lage.fsr4_laenger():
        return UNTESTED, lage.fsr4_laenger()
    if name == 'fsr4' and wert == 'on' and not s and lage is not None and lage.orte.geholte_notizen and not GEHOLTE_NOTIZEN_GEFAHREN:
        return UNTESTED, 'Every run with FSR 4 used title notes of our own. With the ones from Setup it has not been run yet.'
    if name == 'fsr4' and wert == 'off':
        return UNTESTED, ('The game uses its own upscaler here, not MetalFX: with Series X that needs title notes, which Setup can get. '
                          'Every run used FSR 4.' if ohne else 'Every run used FSR 4. MetalFX was only the fallback so far.')
    if name == 'sharpness' and wert != 'game' and ohne:
        return UNTESTED, "It does nothing here: it sharpens after FSR 4 and MetalFX, and the game uses its own upscaler."
    if name == 'sharpness' and wert != 'game':
        return UNTESTED, 'The switch is in the source, nobody has used it yet.'
    if (name, wert) == ('frame_generation', 'redstone'):
        laenger = lage.redstone_laenger(wahl['output']) if lage is not None else ''
        neu = '' if (wahl['output'], wahl['inner']) == REDSTONE_GEFAHREN else NIE_SO_GESPIELT
        if neu and not laenger and wahl['output'] != '1080p':
            neu += ' On an M5 Pro each made picture takes the graphics chip %s ms here, and %s ms at 1080p.' % (REDSTONE_ZEIT[wahl['output']], REDSTONE_ZEIT['1080p'])
        if laenger or neu:
            return UNTESTED, ' '.join(x for x in (laenger, neu) if x)
    if name == 'frame_generation' and wert != 'off' and neue_groesse(wahl):
        return UNTESTED, NIE_SO_GESPIELT
    if name == 'frame_generation' and wert != 'off' and wahl['frame_rate'] != '30':
        return UNTESTED, 'It was only driven with a frame rate of 30.'
    if name == 'frame_rate_shown' and wert != 'max':
        return UNTESTED, '%d of them are real%s.%s One short run with 40 so far.' % (
            int(wert)//2, ', so the controls react more slowly'*(int(wert) <= 40), ' Above 60 only on a screen with more than 60 Hz.'*(int(wert) > 60))
    if (name, wert) == ('hdr', 'on') and wahl['frame_generation'] == 'on':
        return UNTESTED, 'Together with Apple MetalFX frame generation it was only checked in saved pictures so far.'
    if (name, wert) == ('hdr', 'on'):
        return UNTESTED, 'We looked at it for a few minutes only, on the screen of one M5 Pro.'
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
    if (name, wert) == ('m5_shaders', 'on'):
        return UNTESTED, 'Nobody has run it on an M3 or M4 yet.'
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
