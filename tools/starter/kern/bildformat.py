# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Welches Bildformat zu den Bildschirmen dieses Macs passt, und was das Fenster sagt, das ein Mal danach fragt (popups.py, bildwahl). Welche Schirme da sind, weiss nur die App
(app/Screens.swift), entschieden wird hier. Die Groessen dazu stehen in optionen.py, FORMATE.

Die App nennt jeden Schirm so:  built-in 1512x982;external 3440x1440;external 1920x1080 mirrored  (Punkte, nicht Pixel: Es geht nur um die Form).
Im Terminal nennt sie niemand. Dort gibt es keine Frage, und waehlen kann man trotzdem jedes Format."""
import re
from typing import NamedTuple

from . import optionen as o

SCHIRME = 'WINMAC_HYBRID_SCREENS'
BREIT, HOCH = 2.2, 1.69         # Breite durch Hoehe: Ab hier fuellt 21:9 mehr als 16:9 (2,37 gegen 1,78), und darunter 16:10 (1,6). Ein MacBook hat mit dem Rand neben der Kamera 1,54
SEHR_BREIT = 2.6                # ab hier (32:9 hat 3,56) bleiben auch bei 21:9 Balken links und rechts
MIT_KAMERA = 1.58               # so hoch ist nur der Schirm eines MacBooks mit Kamera darin (1,54 bis 1,55). Ohne sie hat er 1,6, und dort fuellt ihn 16:10 schon ganz
SEHR_HOCH = 1.55                # darunter (3:2, 4:3, 5:4, so auch ein iPad neben dem Mac) bleiben auch bei 16:10 Balken oben und unten, aber kleinere als bei 16:9
FRAGE, SPAETER = 'How should the game fill your screen?', 'You can change this later on the tab Picture.'
WENIGER = 'It is less work for the graphics chip.'
# Was ein Bild auf einem M5 Pro laenger dauert, gerechnet und noch nicht gemessen: 8,7 ms je Million Punkte, die das Spiel mehr zeichnet, und etwa so viele ms fuer die groessere Anzeige und
# den Skalierer. Mit den Groessen ab Werk, 1280 x 800 und 1712 x 720, sind es rund 1 und rund 3
JE_MILLION, DAZU = 8.7, {'16x10': .25, '21x9': .6, '20x13': .35}
SPEICHER = '%s more memory. Your %d GB can run out.'       # wie viel: karte_voll.leichter. Auf einem Mac mit 16 GB hat noch niemand so gespielt


class Schirm(NamedTuple):
    eingebaut: bool
    gespiegelt: bool
    form: float


def schirme(umgebung):
    """Alle, auf denen jemand spielt. Ein gespiegelter zeigt nur, was ein anderer zeigt, und auf einem hochkant gestellten spielt niemand. Gibt es nur solche, zaehlen sie doch: Gefragt
    wird auf jedem Mac."""
    aus = []
    for teil in umgebung.get(SCHIRME, '').split(';'):
        m = re.fullmatch(r'(built-in|external) ([1-9]\d{1,5})x([1-9]\d{1,5})( mirrored)?', teil)
        if m:
            aus.append(Schirm(m[1] == 'built-in', bool(m[4]), int(m[2])/int(m[3])))
    return [s for s in aus if s.form > 1 and (s.eingebaut or not s.gespiegelt)] or aus


def art(s):
    """'macbook' (der eingebaute Schirm), 'high' (ein anderer, der etwa 16:10 hat), 'square' (einer, der noch hoeher ist), 'wide', 'ultra' (32:9) oder 'flat' (16:9, so auch der
    eines iMac)"""
    if s.form >= BREIT and not s.eingebaut and not s.gespiegelt:
        return 'ultra' if s.form >= SEHR_BREIT else 'wide'
    return 'flat' if s.form >= HOCH else 'macbook' if s.eingebaut else 'high' if s.form >= SEHR_HOCH else 'square'


def arten(umgebung):
    """Was da ist, das MacBook zuerst. Leer: Niemand nennt die Schirme, und dann fragt auch niemand."""
    da = {art(s) for s in schirme(umgebung)}
    return [a for a in ('macbook', 'high', 'square', 'wide', 'ultra', 'flat') if a in da]


def breit(umgebung):
    """Ist ein breiter Schirm da: aussen, nicht gespiegelt, ab 2,2?"""
    return bool({'wide', 'ultra'} & {*arten(umgebung)})


def mit_kamera(umgebung):
    """Ist der eingebaute Schirm einer mit Kamera darin, neben der ein Streifen liegt?"""
    return any(s.eingebaut and s.form < MIT_KAMERA for s in schirme(umgebung))


def angebot(umgebung, kann):
    """16:9 gibt es immer, die anderen, wenn das Programm sie kann (`kann`), und 21:9 nur mit einem breiten Schirm. In dieser Reihenfolge stehen sie im Fenster, vom hoechsten Bild
    zum breitesten."""
    return [k for k in ('20x13', '16x10', '16x9', '21x9') if k == o.NORMAL or k in kann and (k != '21x9' or breit(umgebung)) and (k != '20x13' or mit_kamera(umgebung))]


NAMEN = dict(macbook='the MacBook', high='the taller screen', square='the squarer screen', wide='the wide screen', ultra='the very wide screen', flat='the other screen')
FUELLT = {'20x13': ('macbook',), '16x10': ('macbook', 'high'), '16x9': ('flat',), '21x9': ('wide',)}
HOEHER = {'macbook', 'high', 'square'}          # hoeher als 16:9: Auf diesen Schirmen wird in 16:10 alles groesser


def vorgewaehlt(da, geht, gb=0):
    """Was hervorgehoben ist, wenn das Fenster aufgeht: 21:9 mit einem breiten Schirm, sonst 16:10 mit einem, der hoeher ist als 16:9 (auch wenn neben dem MacBook einer mit 16:9 steht:
    Auf welchem jemand spielt, weiss hier niemand), sonst 16:9. Es gilt erst mit dem Klick. `gb`: Der Speicher dieses Macs koennte fuer ein anderes Format als 16:9 nicht reichen, dann
    heben wir keines davon hervor."""
    return next(k for k in ('21x9', '16x10', '16x9') if k in geht and (k == o.NORMAL or not gb and (k == '21x9' or HOEHER & {*da})))


def saetze(kennung, da, weniger=True):
    """(In wenigen Worten, der Satz darunter) zu einem Format mit diesen Schirmen (arten): was man sieht, und wo Balken bleiben. `weniger`: Ist 16:9 hier weniger Arbeit als die anderen
    (kostet_mehr)?

    Gemessen im Spiel am 29.12.2026, dieselbe Stelle in allen dreien: Nach oben und unten zeigt es immer genauso viel wie in 16:9, in 16:10 an den Seiten ein Zehntel weniger und in
    21:9 ein Drittel mehr. Wo die Breite des Schirms das Bild begrenzt, ist in 16:10 alles ein Neuntel groesser, auf einem mit 16:9 aber nicht: Dort ist es nur schmaler."""
    voll, balken = [a for a in da if a in FUELLT[kennung]], [a for a in da if a not in FUELLT[kennung]]
    allein = 'left and right' if da[0] in ('wide', 'ultra') or kennung == '16x10' and da[0] == 'flat' or kennung == '20x13' and da[0] != 'square' else 'above and below'
    if kennung == o.NORMAL:
        arbeit = ' '+WENIGER if weniger else ''
        if not balken:
            return ('Fills the whole screen' if len(da) == 1 else 'Fills both screens'), "The game's own shape."+arbeit
        if 'flat' in da:
            wo = 'on '+(NAMEN[balken[0]] if len(balken) == 1 else 'every screen that is not 16:9')
        else:
            wo = allein if len(da) == 1 else 'on both screens' if len(da) == 2 else 'on all screens'
        return "The game's own shape", 'Black bars stay %s.%s' % (wo, arbeit)
    groesser = kennung == '16x10' and HOEHER & {*da}
    sicht = 'A third more at the sides.' if kennung == '21x9' else 'You see a seventh less at the sides.' if kennung == '20x13' else 'A ninth larger, with a tenth less at the sides.' if groesser else 'You see a tenth less at the sides.'
    if not balken:
        return 'Fills the camera strip too' if kennung == '20x13' else 'Fills the whole screen' if len(da) == 1 else 'Fills both screens', sicht
    # Neben 16:10 sind sie auf einem Schirm mit 16:9 duenn, je 5 % der Breite, und auf einem mit 4:3 kleiner als bei 16:9 (je 8 statt 13 % der Hoehe)
    dick = kennung == '21x9' or bool({'wide', 'ultra'} & {*balken})
    wie = 'thick ' if dick else 'smaller ' if balken == ['square'] else '' if 'square' in balken else 'thin '
    if len(da) == 1:
        satz = '%sblack bars stay %s.' % (wie.capitalize(), allein)
    else:
        satz = 'On %s %sblack bars stay.' % (NAMEN[balken[0]] if len(balken) == 1 else 'the others' if voll else 'every screen', wie)
    kurz = 'Fills '+NAMEN[voll[0]] if voll else 'Wider than 16:9' if kennung == '21x9' else 'Larger than 16:9' if groesser else 'Narrower than 16:9'
    return kurz, sicht+' '+satz


def gezeichnet(umgebung):
    """Die Schirme, die das Fenster zeichnet, hoechstens zwei: das MacBook und den breitesten, ohne beide den mit 16:10, den hoeheren oder den mit 16:9. Ein MacBook hat unter der
    Kamera 16:10, und ein breiter Schirm genau 21:9: Die paar Pixel, die einem davon fehlen, saehen in der Zeichnung wie ein Fehler aus."""
    da, form = arten(umgebung), {k: f.ausgabe['1080p'][1][0]/f.ausgabe['1080p'][1][1] for k, f in o.FORMATE.items()}
    aus = [dict(laptop=True, ratio=form['16x10'])]*('macbook' in da)
    if breit(umgebung):
        aus.append(dict(laptop=False, ratio=min(3.6, max(s.form for s in schirme(umgebung))) if 'ultra' in da else form['21x9']))
    hoch = [s.form for s in schirme(umgebung) if art(s) == 'square']
    return aus or [dict(laptop=False, ratio=form['16x10'] if 'high' in da else max([1.25, *hoch]) if hoch else form['16x9'])]


def punkte(kennung, wahl):
    """So viele Punkte zeichnet das Spiel mit dieser Einstellung in diesem Format"""
    b, h = o.groesse(dict(wahl, aspect=kennung))[1]
    return b*h


def kostet_mehr(kennung, wahl):
    """Ist dieses Format mehr Arbeit als 16:9? Fast immer. Die groesste innere Groesse und "The game's choice" gibt es aber nur bei 16:9 (optionen.NUR_16_9): Wer die hat, bekommt mit jedem
    anderen Format eine kleinere, und die Karte hat weniger zu tun"""
    return punkte(kennung, wahl) > punkte(o.NORMAL, wahl)


def laenger(kennung, wahl):
    """So viele ganze ms dauert ein Bild auf einem M5 Pro in diesem Format laenger als in 16:9, in der inneren Groesse, die gewaehlt ist"""
    return max(1, round((punkte(kennung, wahl)-punkte(o.NORMAL, wahl))*JE_MILLION/1e6+DAZU[kennung]))


def kosten(geht, wahl, gb=0):
    """Der eine Satz unter allen, was ein anderes Format als 16:9 kostet, '' = nichts (kostet_mehr). `gb`: So ein Mac hat immer einen langsameren Chip als einen M5 Pro."""
    teile = [(o.FORMATE[k].name, laenger(k, wahl)) for k in ('16x10', '21x9') if k in geht]
    satz = '' if not all(kostet_mehr(k, wahl) for k in geht if k != o.NORMAL) else 'On an M5 Pro, %s takes about %d ms longer per picture%s (calculated)%s.' % (*teile[0], ' and %s about %d ms' % teile[1] if len(teile) > 1 else '', ', here more' if gb else '. A slower chip needs more')
    return ' '.join(filter(None, (satz, gb and SPEICHER % ('Both take' if len(teile) > 1 else teile[0][0]+' takes', gb))))


def frage(umgebung, geht, wahl, gb=0):
    """Was das Auswahlfenster zeichnet und sagt. `geht`: die Formate, die zur Wahl stehen (angebot). `gb`: so viel Speicher hat dieser Mac, wenn er dafuer knapp ist (lage.knapp)"""
    da = arten(umgebung)
    groesse = lambda k: o.FORMATE[k].ausgabe['1080p'][1]
    weniger = all(kostet_mehr(k, wahl) for k in geht if k != o.NORMAL)
    werte = [dict(id=k, name=o.FORMATE[k].name, ratio=groesse(k)[0]/groesse(k)[1], lead=kurz, text=satz) for k in geht for kurz, satz in [saetze(k, da, weniger)]]
    return dict(screens=gezeichnet(umgebung), chosen=vorgewaehlt(da, geht, gb), values=werte, note=kosten(geht, wahl, gb))


def hinweis(kennung, umgebung):
    """Der Satz im Reiter Picture zum gewaehlten Format, meistens keiner: Was es kostet, steht bei den Groessen (fenster.py, groessenhinweis). Ohne breiten Schirm bleibt 21:9
    gewaehlt, und hier steht, wie es dann aussieht."""
    return 'No wide screen is connected, so black bars stay.' if kennung == '21x9' and SCHIRME in umgebung and not breit(umgebung) else ''
