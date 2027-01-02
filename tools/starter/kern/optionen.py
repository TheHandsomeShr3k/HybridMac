# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Was man im Starter einstellen kann: jede Option mit ihrem echten Schalter und der Stelle im Quelltext, dazu, was
davon wirklich schon gefahren wurde und was sich ausschliesst. Die Profile stehen in profiles.json (profile.py).

Ein Schalter steht hier nur, wenn unser Programm oder die Bruecke ihn liest (pruefen/test_belege.py sucht jede Stelle).
"tested" heisst: so lief das Spiel am 24.12.2026 auf einem M5 Pro mit genau diesem Stand. Rechnen und Lesen zaehlt nicht.
Alles, was ein Mensch zu sehen bekommt, ist Englisch."""
import re
from typing import NamedTuple, Optional, Tuple

TESTED, OLDER, UNTESTED = 'tested', 'older', 'untested'
KLEINSTES_BILD = (1280, 720)     # innen nie kleiner, ausser jemand waehlt selbst eine der drei kleineren Groessen aus INNEN, oder ein Profil fuer kleine Grafikkarten
GEHOLTE_NOTIZEN_GEFAHREN = True       # lief FSR 4 bei Series X schon mit den Angaben zum Spiel, die Setup holt? Ja, am 25.12.2026 auf einem M5 Pro
EIGENES_WINE_GEFAHREN = False    # ist das ARM64-Wine, das Setup selbst baut, im Spiel so gut geprueft wie das aus CrossOver? Bis dahin sagt es der Starter dazu


class Format(NamedTuple):
    """Ein Bildformat mit allen seinen Groessen. Die Stufen heissen ueberall wie bei 16:9 ('1080p', '1280x720'), so stehen sie auch in auswahl.json und in den Profilen: Wer das
    Format wechselt, behaelt seine Wahl, und eine Fassung von frueher kann sie noch lesen."""
    name: str           # so heisst es im Fenster
    ausgabe: dict       # Stufe -> (Name, Pixel)
    innen: dict         # Stufe -> Pixel, vom kleinsten Bild zum groessten. Die groesste gibt es nur bei 16:9 (NUR_16_9)


INNEN = {'%dx%d' % p: p for p in ((960, 544), (992, 560), (1120, 624), (1280, 720), (1472, 828), (1664, 936), (1920, 1080), (2560, 1440))}      # dieselbe Liste wie in hooks.rs, render_at
VORGABE_INNEN = {'1080p': '1280x720', '1440p': '1472x828', '4k': '1472x828'}      # Stufe der Ausgabe -> Stufe der inneren Groesse, solange niemand eine andere waehlt. Bei 4K die billigste, die in einem Schritt geht
# Hier steht jede Groesse, und nur hier. Was ein Mensch liest und was das Programm bekommt, kommt alles daraus. Es sind dieselben wie in crates/winmac-loader/src/shape.rs (ein Test
# vergleicht sie), denn eine andere nimmt das Programm nicht: Mehr als 3840 x 2160 koennen weder FSR 4 noch AMD Redstone, und innen ist keine Hoehe ein Vielfaches von 64
FORMATE = {
    '16x9': Format('16:9', {'1080p': ('1080p', (1920, 1080)), '1440p': ('1440p', (2560, 1440)), '4k': ('4K', (3840, 2160))}, INNEN),
    '16x10': Format('16:10', {'1080p': ('1200p', (1920, 1200)), '1440p': ('1600p', (2560, 1600)), '4k': ('4K', (3456, 2160))},
                    dict(zip(INNEN, ((960, 600), (992, 620), (1120, 700), (1280, 800), (1472, 920), (1664, 1040), (1920, 1200))))),
    '21x9': Format('21:9', {'1080p': ('1080p', (2560, 1080)), '1440p': ('1440p', (3440, 1440)), '4k': ('4K', (3840, 1600))},
                   dict(zip(INNEN, ((1296, 544), (1344, 560), (1488, 624), (1712, 720), (1984, 828), (2240, 936), (2560, 1080)))))}
# Was es nur bei 16:9 gibt, und die Stufe, die in einem anderen Format dafuer gilt. In 16:10 waere die groesste ein Vielfaches von 64 hoch, in 21:9 dauerte sie zu lange. Und die Groesse
# des Spiels, zwei Drittel der Ausgabe, passt dort nicht zu seinen Kacheln: Darum nennt der Starter sie ihm immer (umgebung.py, bild)
NUR_16_9 = {'2560x1440': '1920x1080', 'game': '1280x720'}
NORMAL = '16x9'                  # so zeigt das Spiel sein Bild von sich aus, und ohne eine andere Wahl bekommt es keinen Schalter dafuer
AUSGABE = {stufe: pixel for stufe, (_, pixel) in FORMATE[NORMAL].ausgabe.items()}
ZWISCHEN = {'4k': '1440p'}       # ueber diese Ausgabe geht, was fuer 4K zu klein ist (skaliert_auf)
REDSTONE_GEFAHREN = {(NORMAL, '1080p', '1280x720'), ('16x10', '1080p', '1280x720')}      # nur so lief das Spiel lange genug mit AMD Redstone, darum empfehlen wir es nur dort: 16:9 ist gespielt, 16:10 fuenf Minuten gefahren (29.12.2026, M5 Pro, 3,0 bis 3,2 ms je Bild). Rechnen kann es jede Ausgabe, die oben steht, und welche der Plan auf diesem Mac kennt, weiss lage.py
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
    mal: bool = False   # ein Vielfaches (1.5×) statt Prozent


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


def innen_text(f):
    """Der Text zur inneren Groesse fuer ein Format. Was es nur bei 16:9 gibt (NUR_16_9), steht auch nur dort."""
    klein, normal, hd = (f.innen[k] for k in ('960x544', '1280x720', '1920x1080'))
    name, mal = lambda p: '%d × %d' % p, lambda p: '%.3g' % (p[0]*p[1]/(normal[0]*normal[1]))
    voll, wqhd = f.ausgabe['4k'][0], f.innen.get('2560x1440')
    groesste = (", and %s has %s times as many. That is the game's own largest size, native 4K makes it quit while it loads. Its own choice is two thirds of the output. " % (name(wqhd), mal(wqhd))
                if wqhd else '. ')
    return ('The size the game renders at before upscaling, never above the output. The size of the output itself is native: nothing is '
            'scaled up, and FSR 4 or MetalFX only smooths the edges. More pixels show more and cost time: %s has %s times as many as %s%s'
            'The three sizes below %s are for a Mac whose graphics chip cannot keep up: the picture gets softer, and %s has %d %% '
            'fewer pixels to work on. Where the processor holds the game back they bring nothing. The session log counts the slow frames of both, behind "Frames of 50 ms or more". '
            'Every size goes with every output that is not smaller, with FSR 4, with MetalFX and with frame generation. One exception: at %s, frame generation by Apple '
            'MetalFX needs %s or less. What is rendered at %s or less for %s is made %s first, and scaled to the screen from there.' % (
                name(hd), mal(hd), name(normal), groesste,
                name(normal), name(klein), round(100-100*klein[0]*klein[1]/(normal[0]*normal[1])), voll, name(normal), name(normal), voll, name(f.ausgabe[ZWISCHEN['4k']][1])))


AN_AUS = (Wert('on', 'On'), Wert('off', 'Off'))
HOOKS, POP = 'apps/winmac/src/hooks.rs', 'crates/winmac-hle/src/population.rs'
BRUECKE = 'tools/macos/metal-bridge.sh'
EFFEKTE = 'crates/winmac-gpu/src/screen_effects.rs'
# Die Regler der Maus und ihre Schalter. 1× heisst: wie ohne den Regler
MAUS = dict(mouse_speed='WINMAC_MOUSE_SENS', mouse_updown='WINMAC_MOUSE_UPDOWN', mouse_aim='WINMAC_MOUSE_AIM')
WEICH = ('heat_haze', 'distance_blur', 'depth_of_field')        # was das Spiel in der Ferne weich zeichnet. "On" heisst: wie das Spiel
GEZEICHNET = ('playstation', 'nintendo', 'keyboard')        # die Knopfsymbole, die HybridMac zeichnet (WINMAC_PROMPTS). Die von Xbox hat das Spiel selbst
PAD, PADWAHL = 'crates/winmac-hle/src/modules/gameinput.rs', 'crates/winmac-hle/src/modules/gameinput_controller.rs'
BLICK = 'crates/winmac-hle/src/modules/gameinput_look.rs'      # wie weit sich die Kamera mit der Maus dreht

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
    Option('controller', 'Controller', 'controls',
           (Wert('dualsense', 'Controller', 'Best choice: DualSense, DualShock 4, Xbox and more. Only a DualSense is tested. The keyboard works too.'),
            Wert('xbox', 'Controller (backup)', 'Only if yours does not work with the first choice: it goes the long way through Wine. The keyboard works beside it.'),
            Wert('keyboard', 'Keyboard and mouse', 'Click into the game once, then the mouse moves the camera. In a car W is gas '
                 'and S brakes; if not, press G. The guide lists all keys.')),
           'What you play with. "Keyboard and mouse" ignores connected controllers. With the keys, W is gas and S brakes as soon as you sit in a car. If not, press G.',
           (Beleg('WINMAC_CONTROLLER', PADWAHL, 'fn choice_from'),
            Beleg('WINMAC_NATIVE_PADS', PADWAHL, 'fn pads_from'),
            Beleg('WINMAC_HOST_PADS', PAD, 'fn host_pads'),
            Beleg('WINMAC_ONE_PAD', 'crates/winmac-hle/src/modules/gameinput_mac.rs', 'fn one_pad_from_env'),
            Beleg('WINMAC_PAD_RESCUE', PADWAHL, 'fn rescue_on'),
            Beleg('WINMAC_HOST_KEYS', PAD, 'WINMAC_HOST_KEYS'))),
    Option('mouse', 'Mouse beside the controller', 'controls', AN_AUS,
           'With a controller the mouse and the trackpad move the camera too. Off, a bump of the table changes nothing in the game. The keys go on working, and '
           '"Keyboard and mouse" always has the mouse.',
           (Beleg('WINMAC_MOUSE_PAD', PAD, 'fn mouse_plays_says'),)),
    Option('mouse_speed', 'Mouse look speed', 'mouse', (),
           'How fast the camera turns with the mouse and the trackpad. The F10 menu has it too, under Controls.',
           (Beleg('WINMAC_MOUSE_SENS', PAD, 'std::env::var("WINMAC_MOUSE_SENS")'),), Regler(0.5, 3, 0.25, True)),
    Option('mouse_updown', 'Up and down', 'mouse', (),
           'How fast the camera goes up and down with the mouse, next to how fast it turns.',
           (Beleg('WINMAC_MOUSE_UPDOWN', BLICK, 'share("WINMAC_MOUSE_UPDOWN"'),), Regler(0.5, 2, 0.05, True)),
    Option('mouse_aim', 'While aiming', 'mouse', (),
           'How fast the mouse is while you aim, next to how fast it is otherwise. Less makes it easier to hit.',
           (Beleg('WINMAC_MOUSE_AIM', BLICK, 'share("WINMAC_MOUSE_AIM"'),), Regler(0.25, 1.5, 0.05, True)),
    Option('input_guide', 'Button guide in the game', 'controls', AN_AUS,
           "A small strip in the game: which of your keys, or which sign on a DualSense, is which of the game's eight buttons. F9 hides or shows it.",
           (Beleg('WINMAC_INPUT_GUIDE', 'crates/winmac-hle/src/modules/gameinput_guide.rs', 'fn from_env'),)),
    Option('cursor_idle_hide', 'Hide the mouse when idle', 'controls', AN_AUS,
           'The mouse pointer disappears after a few idle seconds while this window is in front and you are not looking around with the mouse, so it does not sit on the picture during controller play. Move the mouse and it is back at once. Off unless you turn it on.',
           (Beleg('WINMAC_CURSOR_IDLE_HIDE', BRUECKE, 'getenv("WINMAC_CURSOR_IDLE_HIDE")'),)),
    Option('button_symbols', 'Button symbols', 'controls',
           (Wert('auto', 'Automatic'), Wert('playstation', 'PlayStation'), Wert('nintendo', 'Nintendo'), Wert('keyboard', 'Keyboard'), Wert('xbox', 'Xbox')),
           "What the game's own hints show. Automatic goes by what you used last: keys for keyboard and mouse, or the signs of your controller.",
           (Beleg('WINMAC_PROMPTS', 'apps/winmac/src/prompts.rs', 'fn style_from'),
            Beleg('WINMAC_PROMPTS_LIVE', 'apps/winmac/src/prompts.rs', 'let always ='),
            Beleg('WINMAC_PROMPTS_FOLLOW', 'apps/winmac/src/prompts.rs', 'fn hands'))),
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
    # Zu sehen erst, wenn winmac.exe und die Bruecke den Schalter kennen (lage.py, bietet). Liest ihn das Programm, gehoert seine Stelle hierher
    Option('aspect', 'Aspect ratio', 'picture', tuple(Wert(k, f.name) for k, f in FORMATE.items()),
           "The shape of the picture. 16:9 is the game's own. 16:10 fills the screen of a MacBook, 21:9 a wide one. Black bars stay where the screen has another shape.",
           (Beleg('', 'tools/starter/kern/umgebung.py', 'WINMAC_PICTURE_ASPECT'),)),
    Option('output', 'Output', 'picture',
           (Wert('1080p', '1080p'), Wert('1440p', '1440p'), Wert('4k', '4K', 'Only a 4K screen shows all of it. Every frame takes longer.')),
           'The size of the finished picture. A larger one costs time, and you never see more than your screen shows. MetalFX already stretches a 1080p or '
           '1440p picture to a 4K screen.',
           (Beleg('WINMAC_OUTPUT', 'crates/winmac-loader/src/resolution.rs', 'pub const SWITCH: &str = "WINMAC_OUTPUT"'),)),
    Option('inner', 'Rendered at', 'picture',
           (*(Wert(n, '%d × %d' % p) for n, p in INNEN.items()), Wert('game', "The game's choice")),
           innen_text(FORMATE[NORMAL]),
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
    # Nur auf einem M1, denn dort lief es noch nie: Es ist aus, bis jemand es einschaltet. Jeder neuere macht es von selbst (umgebung.py, KARTE), und den Schalter gibt es dort nicht
    Option('metalfx_direct', 'Experimental faster MetalFX', 'picture', AN_AUS,
           'Only while FSR 4 is off. MetalFX then works inside each frame and not beside it, so the graphics chip waits less. On my M5 Pro that gave about 5 % more frames per '
           'second and the same picture (measured), and a player with an M2 Max measured 3 %. If the graphics chip drops out or stands still with it, it turns itself off until the game ends.',
           (Beleg('WINMAC_METALFX_DIRECT', 'tools/metal/bridge/mfx-direct.h', 'getenv("WINMAC_METALFX_DIRECT")'),)),
    Option('sharpness', 'Sharpness', 'picture', (Wert('game', "The game's choice"),),
           'Sharpening after upscaling, with FSR 4 and with MetalFX. Any value above 0 adds a pass over the whole picture. MetalFX makes softer what moves, so that is sharpened '
           'even with the choice of the game, and with a value here it never gets less than what stands still. 0 switches that off as well.',
           (Beleg('WINMAC_METALFX_SHARPNESS', BRUECKE, 'WINMAC_METALFX_SHARPNESS'),), Regler(0, 100, 5)),
    Option('texture_filter', 'Texture filter', 'picture',
           (Wert('auto', 'Automatic'), Wert('game', "The game's choice"), *(Wert(n, n+'×') for n in ('2', '4', '8', '16'))),
           'How far away the road ahead stays sharp, and everything else you see at a low angle (anisotropic filtering). More samples keep it sharp farther away and take the graphics '
           'chip some time. Where the game filters like this, it asks for 2× to 16×. Automatic raises that to at least 4× on an M1 or M2, 8× on an M3 or M4 and 16× on an M5 or newer. '
           'A number goes for all of these textures. Those that the game reads with a single sample stay as they are.',
           (Beleg('WINMAC_ANISOTROPY', 'crates/winmac-gpu/src/title_samplers.rs', 'std::env::var("WINMAC_ANISOTROPY")'),
            Beleg('WINMAC_ANISOTROPY_EXACT', 'crates/winmac-gpu/src/title_samplers.rs', 'crate::switch::on("WINMAC_ANISOTROPY_EXACT")'))),
    Option('heat_haze', 'Heat haze', 'picture', AN_AUS,
           'On a hot, sunny day the air over the road flickers, and what stands behind it looks soft and wavy. Off leaves that out.',
           (Beleg('WINMAC_HEAT_HAZE', EFFEKTE, 'Effect::HeatHaze => "WINMAC_HEAT_HAZE"'),)),
    Option('distance_blur', 'Distance blur', 'picture', AN_AUS,
           'The more air and haze there is in between, the softer the game draws what is far away. Off makes far houses clearer. The haze itself stays.',
           (Beleg('WINMAC_DISTANCE_BLUR', EFFEKTE, 'Effect::DistanceBlur => "WINMAC_DISTANCE_BLUR"'),)),
    Option('depth_of_field', 'Depth of field', 'picture', AN_AUS,
           'What the camera is not focused on is blurred. Off leaves that out, in cutscenes too.',
           (Beleg('WINMAC_DEPTH_OF_FIELD', EFFEKTE, 'Effect::DepthOfField => "WINMAC_DEPTH_OF_FIELD"'),)),
    Option('vignette', 'Vignette', 'picture', (),
           "The game makes the corners of the picture darker, as a lens does. 100 % is the game's own setting, 0 % leaves it out. An edge with a colour of its own, such as red, stays.",
           (Beleg('WINMAC_VIGNETTE', 'crates/winmac-gpu/src/vignette.rs', 'const NAME: &str = "WINMAC_VIGNETTE"'),), Regler(0, 100, 5)),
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
    # Zu sehen erst mit AMD Redstone und nur, wo die Bruecke es kann (lage.py, bietet). Was sie dafuer braucht, macht Setup vor dem ersten Start damit (lauf.py, neural_bereiten)
    Option('redstone_neural', 'Redstone on the Neural Engine (experimental)', 'picture', AN_AUS,
           'Only with AMD Redstone. Its two networks run on the Neural Engine of this Mac, and the graphics chip has less to do: in the game on my M5 Pro 1.4 ms for each made picture at '
           '1080p and not 2.6 (measured). On an M3 or M4 it should save more, but I have not measured that. Where there is no time for it, the graphics chip makes the picture as before: '
           'at 1440p above about 30 real frames a second, at 4K above about 15. The first start with it takes up to a minute longer, and so does the first one after an update of macOS.',
           (Beleg('WINMAC_REDSTONE_NEURAL', 'tools/metal/bridge/redstone.h', 'getenv("WINMAC_REDSTONE_NEURAL")'),)),
    # Ebenso. Es braucht beide Schalter: Mehr als zwei Bilder auf einmal passen nur ins Fenster, wenn die Bruecke erst fragt, sobald es eines zu zeigen gibt (docs/tuning.md, WINMAC_FG_PICTURES)
    Option('frame_multiplier', 'Frame multiplier', 'picture', (Wert('2', '2×'), Wert('3', '3×'), Wert('4', '4×')),
           'Only with AMD Redstone. 2× shows one made picture for each real one, 3× up to two and 4× up to three, as many as your screen has room for: at 120 Hz that is 120 a second from 40 real '
           'ones with 3×, and from 30 with 4×. With 60 Hz it changes little. The game itself gets no faster. Each made picture more takes the graphics chip 0.6 to 1.7 ms (measured on an '
           'M5 Pro), and what you do shows about 9 ms later, up to 17 ms in a real one (measured there as well). 3× and 4× ran for a few minutes only so far.',
           (Beleg('WINMAC_FG_PICTURES', BRUECKE, 'getenv("WINMAC_FG_PICTURES")'),
            Beleg('WINMAC_FG_LATE', BRUECKE, 'getenv("WINMAC_FG_LATE")'))),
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
           "How far away the world keeps its detail. 100 % is the game's own setting: it draws some houses and signs far away more finely, and takes the graphics chip of an M5 Pro about 4 % longer for each frame (measured).",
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
           "macOS: Apple's Metal HUD. WinMac: the frame counter of the graphics bridge. FPS counts real frames. With frame generation, total next to it counts the generated ones as well.",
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
            Beleg('WINMAC_AUDIO_WATCH', 'crates/winmac-hle/src/modules/audio_watch.rs', 'WINMAC_AUDIO_WATCH'),
            Beleg('WINMAC_SOUND_PICTURE', 'crates/winmac-hle/src/modules/sound_picture.rs', 'WINMAC_SOUND_PICTURE'))),
)
NACH_ID = {o.id: o for o in OPTIONEN}
# Nur das hier macht ein Profil aus. Fassung, Controller, Anzeige, Zwischenbilder und Aufzeichnung sind Sache des Menschen und des Macs:
# Wer einen anderen Controller nimmt, faehrt immer noch "Standard".
IM_PROFIL = ('console', 'output', 'inner', 'fsr4', 'sharpness', 'frame_rate', 'raytracing', 'draw_distance', 'pedestrians', 'traffic')
STILLE_ZWEITNAMEN = {'an': 'on', 'aus': 'off', '4K': '4k', **{f.name: k for k, f in FORMATE.items()}, **{n+x: n for n in '234' for x in 'x×'}}      # so ruft die Shader-Werkstatt den Starter noch auf, und so schreibt man 4K, 16:10 und 3×
# Was es nicht mehr gibt und alte Logs noch nennen: eine zweite Fassung, alles unter Rosetta (bis zum 25.12.2026), und einen Schalter der Zwischenbilder, der jetzt immer an ist
FRUEHER = {('version', 'classic'): 'Classic'}
FRUEHERE_OPTIONEN = {'frame_generation_cleanup': Option('frame_generation_cleanup', 'FG motion clean-up', 'picture', AN_AUS, '', ())}

# So lief der Hybrid am 24.12.2026 ab 11:27, auch die Aufzeichnung lief dort mit. Bis zum 26.12.2026 war sie hier trotzdem aus. Jetzt ist sie an: Geht etwas
# schief, gibt es das Log schon, und niemand muss den Fehler noch einmal herbeispielen. Wer eine Fassung von vorher hat, kommt einmal darauf (umstieg.py)
STANDARD = dict(version='hybrid', console='x', controller='dualsense', mouse='on', mouse_speed=1.0, mouse_updown=1.0, mouse_aim=1.0, input_guide='off', cursor_idle_hide='off', button_symbols='auto', first_person='off', display='gamemode', aspect=NORMAL, output='1080p', inner='1280x720',
                fsr4='on', metalfx_direct='off', sharpness='game', texture_filter='auto', heat_haze='on', distance_blur='on', depth_of_field='on', vignette=100, frame_rate='30', frame_generation='off', redstone_neural='on', frame_multiplier='2', frame_rate_shown='max', anti_lag='on', hdr='on', raytracing='on', draw_distance=0.7, pedestrians=0.5,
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
            zahl = float(str(wert).replace(',', '.').rstrip('x×' if o.regler.mal else '%'))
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
            (id != 'frame_rate_shown' or wahl['frame_generation'] != 'off') and (id != 'mouse' or wahl['controller'] != 'keyboard') and
            (id != 'metalfx_direct' or wahl['fsr4'] == 'off') and (id not in ('redstone_neural', 'frame_multiplier') or wahl['frame_generation'] == 'redstone') and (
            id not in MAUS or wahl['controller'] == 'keyboard' or wahl['mouse'] == 'on'))


def marke(name, wert, wahl, lage=None):
    """Das kleine graue Wort neben der Option, '' = geprueft."""
    s = stand(name, wert, wahl, lage)[0]
    if name == 'log':       # gemeint ist das Spielen ohne Log, nicht das Log
        return {TESTED: '', OLDER: 'Playing without a log was only tested with an older build.', UNTESTED: 'Playing without a log is untested.'}[s]
    return {TESTED: '', OLDER: 'older build', UNTESTED: 'untested'}[s]


NUR_AUF, AB_M3 = {'m5_shaders': (1009,), 'metalfx_direct': (1007,)}, 1009
EXPERIMENTE = (*NUR_AUF, 'redstone_neural', 'frame_multiplier')         # was erst wenige Macs kennen: Nach einem Haenger bald nach dem Start geht es von selbst aus (wache.py, zurueck)


def gibt_es(id, familie):
    """Gibt es diese Option auf einem Chip dieser GPU-Familie ueberhaupt? "M3/M4 Experimental Shader Speedup" nur auf M3 und M4 (Apple9): Ein M5 laeuft immer so, und fuer M1
    und M2 spricht nichts dafuer. "Experimental faster MetalFX" nur auf einem M1: Ab dem M2 macht es der Chip von selbst, wo macOS ihn laesst. AMDs Netze auf der Neural Engine
    erst ab dem M3: Die der beiden davor schafft zu wenig, und niemand hat es dort versucht."""
    return (familie or 0) >= AB_M3 if id == 'redstone_neural' else id not in NUR_AUF or familie in NUR_AUF[id]


def experimente(wahl):
    """Die davon, die an sind und etwas tun, fuer Protokoll und Bericht. Ein Log von frueher kennt nicht jede"""
    return ''.join(', %s on' % NACH_ID[n].titel for n in EXPERIMENTE if wahl.get(n) == 'on' and (n != 'metalfx_direct' or wahl.get('fsr4') == 'off') and
                   (n != 'redstone_neural' or wahl.get('frame_generation') == 'redstone'))+(', %s %d×' % (NACH_ID['frame_multiplier'].titel, vielfaches(wahl)))*(vielfaches(wahl) > 2)


def ohne_experimente(namen):
    """Diese davon wieder aus. Beim Vielfachen heisst das 2×"""
    return {n: '2' if n == 'frame_multiplier' else 'off' for n in namen}


def vielfaches(wahl):
    """So viele Bilder je echtem zeigen die Zwischenbilder hoechstens, dieses mitgezaehlt. Mehr als 2 macht nur AMD Redstone. Ein Log von frueher kennt die Option nicht, und eines von einer
    spaeteren Fassung vielleicht einen Wert, den es hier nicht gibt"""
    return {'3': 3, '4': 4}.get(wahl.get('frame_multiplier'), 2) if wahl.get('frame_generation') == 'redstone' else 2


def format_von(wahl):
    """Das Bildformat dieser Wahl mit allen seinen Groessen. Ein Log und eine Einstellung von frueher kennen es nicht: Dort war es 16:9."""
    return FORMATE.get(wahl.get('aspect'), FORMATE[NORMAL])


def normal(wahl):
    """Zeigt das Spiel sein Bild in seinem eigenen Format? Alles, was wir gemessen und gespielt haben, war so."""
    return format_von(wahl) is FORMATE[NORMAL]


def ausgabe(wahl, stufe=None):
    """Die Ausgabe in Pixeln"""
    return format_von(wahl).ausgabe[stufe or wahl['output']][1]


def ueber_1080p(wahl):
    """Hat das fertige Bild mehr Pixel als 1920 x 1080? Das hat es auch bei der kleinsten Ausgabe von 16:10 und 21:9."""
    return ausgabe(wahl) != AUSGABE['1080p']


def kleinstes(wahl):
    """KLEINSTES_BILD in diesem Format"""
    return format_von(wahl).innen['%dx%d' % KLEINSTES_BILD]


def im_format(satz, wahl):
    """Ein Satz, der fuer 16:9 geschrieben ist, mit den Groessen und Namen des gewaehlten Formats. Bei 16:9 bleibt er, wie er ist."""
    f = format_von(wahl)
    if normal(wahl):
        return satz
    neu = {'%d × %d' % INNEN[k]: '%d × %d' % p for k, p in f.innen.items()}
    for (alt, a), (name, b) in zip(FORMATE[NORMAL].ausgabe.values(), f.ausgabe.values()):
        neu.update({alt: name, '%d × %d' % a: '%d × %d' % b})
    return re.sub(r'\d+ × \d+|\b\d+[pK]\b', lambda m: neu.get(m[0], m[0]), satz)


# Was bei 3× und 4× anders ist: (Satz, so heisst er dann, was darin steht)
MEHR = {'frame_generation': ('Adds a picture between every two real ones.', 'Adds up to %s pictures between real ones.', ('two', 'three')),        # nicht laenger als sonst: Auf der Seite ist keine Zeile mehr frei
        'frame_rate_shown': ('Half of them are real.', 'At most half of them are real, and often only %s.', ('a third', 'a quarter'))}


def text(x, wahl):
    """Was diese Option tut, mit den Groessen des gewaehlten Formats und den Zahlen des gewaehlten Vielfachen"""
    if x.id in MEHR and vielfaches(wahl) > 2:
        alt, neu, worte = MEHR[x.id]
        return x.text.replace(alt, neu % worte[vielfaches(wahl)-3])
    return innen_text(format_von(wahl)) if x.id == 'inner' else im_format(x.text, wahl)


def mehr_pixel(wahl):
    """Um so viel Prozent mehr Pixel als bei 16:9 hat das fertige Bild mit dieser Ausgabe (gerechnet aus FORMATE)"""
    (b, h), (bn, hn) = ausgabe(wahl), AUSGABE[wahl['output']]
    return round(100*b*h/(bn*hn)-100)


def werttext(name, w, wahl):
    """Der Satz unter einem Wert, mit den Groessen des gewaehlten Formats. Ein Schirm, der alles von 3456 x 2160 zeigt, heisst nirgends 4K: Da stehen die Pixel."""
    if (name, w.id) == ('output', '4k') and not normal(wahl):
        return 'Only a screen with %d × %d pixels or more shows all of it. Every frame takes longer.' % ausgabe(wahl, '4k')
    return im_format(w.text, wahl)


def zeigen(name, wert, wahl=None):
    """Wert so, wie ihn die Oberflaeche und das Terminal schreiben. Bei einer Groesse gehoert `wahl` dazu: Sie heisst in jedem Format anders. Und bei AMD Redstone steht mit `wahl`
    auch da, wie viele Bilder es je echtem sind, wenn es mehr als 2 sind."""
    if wahl and (name, wert) == ('frame_generation', 'redstone') and vielfaches(wahl) > 2:
        return '%s %d×' % (zeigen(name, wert), vielfaches(wahl))
    if wahl and not normal(wahl) and wert != 'game':
        if name == 'output':
            return format_von(wahl).ausgabe[wert][0]
        if name == 'inner':
            return '%d × %d' % format_von(wahl).innen.get(wert, INNEN[wert])
    o = NACH_ID.get(name) or FRUEHERE_OPTIONEN[name]
    for w in o.werte:
        if w.id == wert:
            return w.name
    if not o.regler:
        return FRUEHER.get((name, wert), str(wert))
    return '%g×' % wert if o.regler.mal else '%d %%' % round(wert if o.regler.bis > 2 else wert * 100)


def zeilen(wahl):
    """[(Titel, Wert)] fuer das Protokoll. Eines von frueher nennt auch, was es nicht mehr gibt. Das Format steht nur da, wenn es ein anderes ist als sonst, und
    ein Regler der Maus, wenn jemand ihn bewegt hat. Das Vielfache steht schon bei AMD Redstone (zeigen)."""
    return [('Mouse, '*(n in ('mouse_updown', 'mouse_aim'))+(x.titel.lower() if n in ('mouse_updown', 'mouse_aim') else x.titel), zeigen(n, w, wahl)) for n, w in wahl.items()
            for x in [NACH_ID.get(n) or FRUEHERE_OPTIONEN.get(n)] if x and (n, w) != ('aspect', NORMAL) and n != 'frame_multiplier' and not (n in MAUS and w == 1)]


def wertname(name, w, wahl):
    """So heisst ein Wert in der Auswahl. Dort steht auch, welche innere Groesse genau die der Ausgabe ist. AMD Redstone heisst dort immer gleich: Neben "Frame generation" ist fuer mehr kein Platz."""
    return zeigen(name, w.id, wahl if name != 'frame_generation' else None)+(', native' if name == 'inner' and format_von(wahl).innen.get(w.id) == ausgabe(wahl) else '')


def innen_stufe(wahl):
    """Die Stufe, in der das Spiel zeichnet: die gewaehlte, oder was in diesem Format dafuer gilt (NUR_16_9). 'game' gibt es nur bei 16:9."""
    return wahl['inner'] if normal(wahl) else NUR_16_9.get(wahl['inner'], wahl['inner'])


def groesse(wahl):
    """(Ausgabe, innen) in Pixeln, so wie hooks.rs sie rechnet. Ueberlaesst man es dem Spiel, sind es zwei Drittel."""
    aus, stufe = ausgabe(wahl), innen_stufe(wahl)
    return aus, (round(aus[0] * 2 / 3), round(aus[1] * 2 / 3)) if stufe == 'game' else format_von(wahl).innen[stufe]


def kleiner(innen):
    """Ist diese Stufe weniger, als das Spiel bei 1080p selbst nimmt?"""
    return innen < KLEINSTES_BILD


def paar(aussen, innen):
    """Geht `innen` mit dieser Ausgabe (beides in Pixeln) in einem Schritt? Dieselbe Regel wie render_at in hooks.rs: nie groesser als die Ausgabe und je Seite
    weniger als dreifach vergroessert. Darueber braucht FSR 4 Gewichte, die es hier nicht gibt, und weiter reichen auch MetalFX und AMD Redstone nicht."""
    return all(i <= a < 3*i for a, i in zip(aussen, innen))


def skaliert_auf(wahl):
    """Auf welche Ausgabe FSR 4 oder MetalFX rechnet, und damit auch die Zwischenbilder: fast immer auf die gewaehlte. Was fuer 4K zu klein ist, geht ueber 1440p. Von dort
    kommt es auf die Groesse des Fensters wie jedes Bild, das kleiner ist als das Fenster (present in metal-bridge.sh). So geht jede innere Groesse mit jeder Ausgabe.

    Welche Stufen das sind, entscheidet 16:9 fuer alle Formate. In 16:10 ginge auch 1280 x 800 in einem Schritt, in 21:9 jede. Dann gaebe es dort aber mit genau den Groessen, die
    schnell sein sollen, keine Zwischenbilder von MetalFX, denn die sind bei 4K zu langsam (sperre)."""
    aus, stufe = wahl['output'], innen_stufe(wahl)
    return ZWISCHEN.get(aus, aus) if stufe != 'game' and not paar(AUSGABE[aus], INNEN[stufe]) else aus


def neue_groesse(wahl):
    """Braucht dieses Paar aus Ausgabe und innerer Groesse den Schalter WINMAC_RENDER_AT? In einem anderen Format als 16:9 immer: Das Programm nimmt es sonst nicht (shape.rs, wanted)."""
    return not normal(wahl) or wahl['inner'] != 'game' and (wahl['output'], wahl['inner']) not in (ALTES_PAAR_S if wahl['console'] == 's' else ALTE_PAARE)


def holt_mehr(wahl):
    """Welche Einstellung ('aspect', 'output' oder 'inner') einer Series S 1,3 GB mehr Speicher nimmt, '' = keine. Dort gibt winmac.exe bei mehr als 1920 x 1080 oder mehr als 1280 x 720
    innen 922 MB fuer Zeichenflaechen und 413 MB an anderer Stelle mehr her (resolution.rs, patch_beside_plane). Jede Groesse eines anderen Formats ist mehr als das."""
    if wahl['console'] != 's' or wahl.get('version') == 'original':
        return ''
    return 'aspect' if not normal(wahl) else 'output' if wahl['output'] != '1080p' else 'inner' if groesse(wahl)[1] > KLEINSTES_BILD else ''


def echte_bilder(wahl):
    """Wie viele Bilder je Sekunde das Spiel selbst hoechstens zeichnet, None = keine Grenze. Mit Zwischenbildern zaehlt auch die Grenze fuer beide zusammen: Die
    Haelfte davon ist echt, mit 3× und 4× hoechstens die Haelfte. Ein Log von frueher kennt nicht jede Einstellung."""
    takt, beide = str(wahl.get('frame_rate', '30')), str(wahl.get('frame_rate_shown', 'max'))
    grenzen = [int(takt)] if takt.isdigit() else []
    if beide.isdigit() and wahl.get('frame_generation', 'off') != 'off':
        grenzen.append(int(beide)//2)
    return min(grenzen, default=None)


# Zwischenbilder entstehen aus Tiefe und Bewegung. Die gibt das Spiel nur einem Skalierer von uns (fidelityfx/spatial.rs)
EIGENER_SKALIERER = 'Otherwise the game uses its own upscaler, and frame generation gets no motion to work with.'


def sperre(name, wert, wahl, lage=None):
    """Warum dieser Wert hier nicht geht, '' = er geht. `wahl` ist die uebrige Einstellung, `lage` der Mac (kern/lage.py)."""
    s = wahl['console'] == 's'
    if name == 'inner':
        if wert in NUR_16_9 and not normal(wahl):
            return 'Only with 16:9. %s' % ('In %s HybridMac sets the size.' % format_von(wahl).name if wert == 'game' else 'The largest here is %d × %d.' % format_von(wahl).innen[NUR_16_9[wert]])
        if wert == 'game' and wahl['output'] == '1080p':
            return 'At 1080p the game chooses 1280 × 720 anyway.'
        if wert != 'game' and not paar(ausgabe(wahl, skaliert_auf(dict(wahl, inner=wert))), format_von(wahl).innen[wert]):
            return 'Larger than the output.'
    hier = lage.sperre(name, wert, wahl) if lage else ''
    if name == 'frame_generation' and wert != 'off' and not hier:
        if wert == 'redstone' and wahl['fsr4'] != 'on':
            return 'Only with FSR 4.'
        if wert == 'on' and skaliert_auf(wahl) == '4k':
            return im_format('Not at 4K with more than 1280 × 720: it works on the finished picture, and that would take too long there.', wahl)
        if not s and wahl['output'] != '1080p' and wahl['inner'] == 'game':
            return 'Not with the size the game chooses. ' + EIGENER_SKALIERER
    if name == 'frame_rate_shown' and wert != 'max' and wahl['frame_generation'] != 'off' and wahl['frame_rate'] != 'max' and not hier:
        meist = vielfaches(wahl)*int(wahl['frame_rate'])          # zu jedem echten Bild eines dazu, oder zwei oder drei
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
    vorgabe = VORGABE_INNEN[wahl['output']]
    return vorgabe if name == 'inner' and vorgabe in frei else frei[0]


def moeglich(name, wahl, lage=None):
    return [w.id for w in NACH_ID[name].werte if not sperre(name, w.id, wahl, lage)]


# Was von was abhaengt: zuerst die Fassung und die Konsole, dann das Bildformat, die Ausgabe und die innere Groesse
REIHE = ('version', 'console', 'aspect', 'output', 'inner', 'fsr4', 'metalfx_direct', 'frame_rate', 'frame_generation', 'redstone_neural', 'frame_multiplier', 'frame_rate_shown', 'anti_lag', 'hdr', 'raytracing', 'sharpness', 'texture_filter', *WEICH, 'vignette', 'controller', 'mouse', *MAUS, 'input_guide', 'cursor_idle_hide', 'button_symbols',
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
            alt, statt = wahl[name], NUR_16_9.get(wahl[name]) if name == 'inner' and not normal(wahl) else None      # die naechste Stufe, wenn es an nichts anderem liegt als am Format
            wahl[name] = statt if statt in frei and not sperre(name, alt, dict(wahl, aspect=NORMAL), lage) else ersatz(name, frei, wahl)
            if (name, wahl[name]) == ('console', 's'):      # die Groessen waren fuer die andere gemeint und kosten auch hier Zeit
                wahl.update(output='1080p', inner=VORGABE_INNEN['1080p'])
            if name != 'inner':      # ergibt sich aus der Ausgabe, das muss niemand gesagt bekommen
                titel, neu = NACH_ID[name].titel, zeigen(name, wahl[name], wahl)      # beim Controller heissen beide gleich, dann sagt der Satz, was nicht geht
                saetze.append('%s: %s. %s%s' % (titel, neu if neu != titel else 'not "%s"' % zeigen(name, alt, wahl), zeigen(name, alt, wahl)+': ' if name == 'version' else '', grund))
    return wahl, saetze


def fehler(wahl, lage=None):
    """Alle gesperrten Werte der Wahl mit Grund."""
    return [('HybridMac cannot start here. ' if n == 'version' else '%s "%s" does not work here. ' % (NACH_ID[n].titel, zeigen(n, wahl[n], wahl)))+g for n in REIHE
            for g in [sperre(n, wahl[n], wahl, lage)] if g]


# Bilder je Sekunde je Konsole und Paar aus Ausgabe und innerer Groesse: kurze Fahrten am 25.12.2026 (Series S am 27.12.) auf einem M5 Pro mit 16 GPU-Kernen,
# FSR 4, Strahlen, die Figur stand still in der Stadt. Niemand hat dabei auf einen Schirm gesehen, die Bilder wurden danach angesehen
PROBEN = dict(x={('1080p', '1472x828'): 29, ('1080p', '1920x1080'): 24, ('1440p', '1280x720'): 30, ('1440p', '2560x1440'): 17,
                 ('4k', '1472x828'): 24, ('4k', '1920x1080'): 20, ('4k', '2560x1440'): 15},
              s={('1440p', '1472x828'): 28, ('4k', '1472x828'): 25, ('4k', '2560x1440'): 13})
KURZ_GEFAHREN = ('1080p', '960x544')        # am 29.12.2026, neben denselben Wegen mit 1280x720
FRUEHER_GEFAHREN = ('s', '1080p', '1120x624')       # von den kleinen Groessen nur diese, am 21. und 22.12.2026: mit Fassungen von damals hiess sie "balanced"


def probe(wahl):
    """Wie viele Bilder je Sekunde es mit diesen Groessen waren, oder None, wo es keine solche Fahrt gab."""
    return PROBEN[wahl['console']].get((wahl['output'], wahl['inner'])) if (wahl['fsr4'], wahl['raytracing']) == ('on', 'on') and normal(wahl) else None


def probiert(wahl):
    bilder, zwei = probe(wahl), '%s rendered at %s' % (zeigen('output', wahl['output'], wahl), 'the size the game picks' if wahl['inner'] == 'game' else zeigen('inner', wahl['inner'], wahl))
    if not bilder and normal(wahl) and (wahl['output'], wahl['inner']) in PROBEN[wahl['console']]:
        return '%s ran only with FSR 4 and ray tracing so far.' % zwei
    return ('%s ran for about a minute only, standing still, with about %d frames per second on an M5 Pro.' % (zwei, bilder) if bilder else 'Nobody has run %s yet.' % zwei)


NIE_SO_GESPIELT = 'Nobody has played with it at this size yet.'


def redstone_gefahren(wahl):
    return (wahl.get('aspect', NORMAL), wahl['output'], wahl['inner']) in REDSTONE_GEFAHREN


def stand(name, wert, wahl, lage=None):
    """(tested | older | untested, Satz dazu) fuer diesen Wert in dieser Einstellung, mit `lage` auch auf diesem Mac."""
    if (name, wert) == ('input_guide', 'on'):
        return UNTESTED, 'Try F9 to hide the guide. The guide still needs a test in the game.'
    if (name, wert) == ('mouse', 'off'):
        return UNTESTED, 'Nobody has played with it yet.'
    if name in MAUS and wert != 1:
        return UNTESTED, 'Not tried in the game yet.'
    if (name, wert) == ('first_person', 'on'):
        return UNTESTED, 'Tried in the game for some seconds only, on foot and in a car.'
    if name == 'version' and wert != 'original' and lage is not None and lage.ungeprueft():
        return UNTESTED, lage.ungeprueft()
    neues_wine = lage is not None and lage.orte.hybrid.eigenes_wine and not EIGENES_WINE_GEFAHREN
    if (name, wert) == ('version', 'hybrid') and neues_wine:
        return UNTESTED, ('With the Wine that Setup builds the game ran in more than 40 test drives on 25 Dec 2026, up to five minutes each, but full screen '
                          'with Game Mode, sound and a real controller for only a few minutes.')
    s = wahl['console'] == 's'
    if name == 'aspect' and wert != NORMAL:
        return UNTESTED, 'Nobody has played with it yet.'
    if name in ('output', 'inner') and not normal(wahl):        # was unten steht, haben wir nur bei 16:9 gesehen
        return UNTESTED, probiert(mitziehen(dict(wahl, **{name: wert}), {name: wert}, lage, wahl))
    if name == 'version' and wert == 'original':
        return UNTESTED, 'Runs as its author published it, only without generated frames. I have not tested it from this starter.'
    if name == 'console' and wert == 's' or name == 'inner' and s and (wahl['output'], wert) in ALTES_PAAR_S:
        return TESTED, ''
    ohne = lage is not None and not s and not lage.notizen        # dann nimmt das Spiel seinen eigenen Skalierer (lage.py, notizen)
    if name in ('output', 'inner'):
        neu = mitziehen(dict(wahl, **{name: wert}), {name: wert}, lage, wahl)          # mit einer anderen Ausgabe kaeme deren Vorgabe
        if (neu['console'], neu['output'], neu['inner']) == FRUEHER_GEFAHREN:
            return OLDER, 'It ran on 21 and 22 Dec 2026 with an older build, not with this one yet.'
        if (neu['output'], neu['inner']) == KURZ_GEFAHREN:
            return UNTESTED, 'It ran for a few minutes only so far, on 29 Dec 2026: on foot, on one M5 Pro, as a Series X with FSR 4.'
        if neu['output'] == '4k' or neue_groesse(neu) or name == 'output' and wert == '1440p' and neu['inner'] == 'game':
            return UNTESTED, probiert(neu)
    if name == 'frame_rate' and wert != '30':
        return UNTESTED, ('Without a limit it ran for a few minutes only, standing still, and the clock of the game kept its pace. ' if wert == 'max' else
                          'This limit has not run yet. ')+(
            'Nobody has driven a car with more than 30 frames per second yet.')
    if name == 'output' and wert == '1440p' or name == 'inner' and wert == '1472x828':
        return UNTESTED, '20 test runs on 22 and 23 Dec 2026 with an older build that ran through Rosetta, none with this one.'
    if name == 'inner' and wert == 'game':
        return UNTESTED, probiert(dict(wahl, inner=wert)) if s else 'Never run. The game probably uses its own upscaler then instead of FSR 4.'
    if name == 'fsr4' and wert == 'on' and lage is not None and lage.fsr4_laenger():        # auf M3 und M4 haben Spieler damit gemessen, und dort ist es empfohlen (profiles.json)
        return TESTED if lage.familie == 1009 else UNTESTED, lage.fsr4_laenger()
    if name == 'fsr4' and wert == 'on' and not s and lage is not None and lage.orte.geholte_notizen and not GEHOLTE_NOTIZEN_GEFAHREN:
        return UNTESTED, 'Every run with FSR 4 used title notes of my own. With the ones from Setup it has not been run yet.'
    if name == 'fsr4' and wert == 'off':
        return UNTESTED, ('The game uses its own upscaler here, not MetalFX: with Series X that needs title notes, which Setup can get. '
                          'My test drives used FSR 4.' if ohne else 'I nearly always play with FSR 4. MetalFX ran for a few minutes here, and players use it on M1 to M4.')
    if (name, wert) == ('metalfx_direct', 'on'):
        return UNTESTED, ('It does nothing here: the game uses its own upscaler, not MetalFX.' if ohne else
                          'Nobody has played with it on an M1 yet. Please send me the log after a longer session, whether it helped or not.')
    if (name, wert) == ('redstone_neural', 'on') and wahl['frame_generation'] == 'redstone':        # ohne AMD Redstone tut es nichts
        return UNTESTED, 'It ran for a few minutes only so far, on one M5 Pro. Please send me the log after a longer session, whether it helped or not.'
    if name == 'frame_multiplier' and wert != '2' and wahl['frame_generation'] == 'redstone':
        return UNTESTED, 'It ran for a few minutes only so far, on one M5 Pro. Please send me the log after a longer session, and say how smooth it looks.'
    if name == 'sharpness' and wert != 'game' and ohne:
        return UNTESTED, "It does nothing here: it sharpens after FSR 4 and MetalFX, and the game uses its own upscaler."
    if name == 'sharpness' and wert != 'game':
        return UNTESTED, 'The switch is in the source, nobody has used it yet.'
    if (name, wert) == ('texture_filter', 'auto'):
        return UNTESTED, 'It ran for a few minutes only so far, on one M5 Pro. How much time it takes nobody has measured yet.'
    if name == 'texture_filter' and wert != 'game':
        return UNTESTED, 'Nobody has played with it yet.'
    if name in WEICH and wert == 'off' or name == 'vignette' and wert != 100:
        return UNTESTED, 'Nobody has played with it yet.'
    if (name, wert) == ('frame_generation', 'redstone'):
        laenger = lage.redstone_laenger(skaliert_auf(wahl), normal(wahl)) if lage is not None else ''
        neu = '' if redstone_gefahren(wahl) or laenger and not normal(wahl) else NIE_SO_GESPIELT        # in einem anderen Format steht "untested" schon an jeder Zeile, und dieser Satz ist lang genug
        if neu and not laenger and wahl['output'] != '1080p' and normal(wahl):        # gemessen sind nur die Ausgaben von 16:9
            neu += ' On an M5 Pro each made picture takes the graphics chip %s ms here, and %s ms at 1080p.' % (REDSTONE_ZEIT[skaliert_auf(wahl)], REDSTONE_ZEIT['1080p'])
        mal = vielfaches(dict(wahl, frame_generation=wert))
        mehr = '%d× ran for a few minutes only so far.' % mal if mal > 2 and not laenger else ''        # vor dem M5 ist kein Platz dafuer. Der Text der Option sagt es auch
        if laenger or neu or mehr:
            return UNTESTED, ' '.join(x for x in (laenger, neu, mehr) if x)
    if name == 'frame_generation' and wert != 'off':
        rat = lage.metalfx_kostet(wahl['output'], normal(wahl)) if lage is not None else ''
        neu = NIE_SO_GESPIELT if neue_groesse(wahl) else 'It was only driven with a frame rate of 30.' if wahl['frame_rate'] != '30' else ''
        return UNTESTED if neu else TESTED, ' '.join(x for x in (rat, neu) if x)
    if name == 'frame_rate_shown' and wert != 'max':
        return UNTESTED, '%s%d of them are real%s.%s One short run with 40 so far.' % (
            'Up to '*(vielfaches(wahl) > 2), int(wert)//2, ', so the controls react more slowly'*(int(wert) <= 40), ' Above 60 only on a screen with more than 60 Hz.'*(int(wert) > 60))
    if (name, wert) == ('hdr', 'on') and wahl['frame_generation'] == 'on':
        return UNTESTED, 'Together with Apple MetalFX frame generation it was only checked in saved pictures so far.'
    if (name, wert) == ('hdr', 'on'):
        return UNTESTED, 'I looked at it for a few minutes only, on the screen of one M5 Pro.'
    if name == 'raytracing' and wert == 'off':
        return UNTESTED, ('Every run used ray tracing. Some shaders are only needed without it. If they are not prepared yet, the game '
                          'builds them while you play.')
    if name == 'draw_distance' and wert != 0.7:
        return UNTESTED, 'I nearly always play with 70 %. 100 % ran for a few minutes only so far, on one M5 Pro.' if wert == 1.0 else 'I have only used 70 % and 100 % so far.'
    if name in ('pedestrians', 'traffic') and wert != 0.5:
        if wert == 1.0:
            return OLDER, 'Run at 100 % on 24 and 25 Dec 2026 with an older build, with this one only at 50 %.'
        return UNTESTED, 'Only 50 % and 100 % were run.'
    if name == 'prewarmed' and wert == 'off':
        return UNTESTED, 'Every run started with a prepared cache.'
    if (name, wert) == ('m5_shaders', 'on'):
        return UNTESTED, 'Players have run it on M3 and M4, for up to an hour at a time. Some of these sessions ended with a hang, as some do without it.'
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
    if name == 'cursor_idle_hide' and wert == 'on':
        return UNTESTED, 'The pointer returns as soon as the mouse moves. Used in short test runs so far.'
    return TESTED, ''
