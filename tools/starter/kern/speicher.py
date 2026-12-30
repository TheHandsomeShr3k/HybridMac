# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Wurde der Speicher des Spiels waehrend der Sitzung immer mehr, und wessen Teil davon am meisten? In sechs langen Protokollen bis zum 28.12.2026 (54 bis 136 Minuten) waren es 23 bis
37 MB je Minute ohne Ende, auf einem Mac mit 16 GB also irgendwann mehr, als er hat, und kein Protokoll sagte, bei wem. Aus den Zeilen der Bruecke: alle 5 s, was macOS dem Spiel anrechnet
und was in den Vorraeten der Karte liegt (metal-bridge.sh, say_memory), einmal je Minute, wem der Rest gehoert (tools/metal/bridge/memory-posts.h).
Und reichte der Speicher des Macs fuer alles, was offen war (knapp)?"""
import bisect
import collections
import re
import statistics

ANFANG = b'winmac_metal: '
POSTEN = b'winmac_metal: memory posts, minute '
ZIELE = b'metal targets: '                      # je Minute: die Bilder, in die das Spiel zeichnet (crates/winmac-gpu/src/metal/targets.rs)
AUFGABE = re.compile(rb'task: footprint (\d+) MiB .*?graphics (\d+) ')
VORRAETE = re.compile(rb'by kind: wraps [\d.]+ GiB, buffers ([\d.]+) GiB, textures ([\d.]+) GiB, tex heaps \d+ \(([\d.]+) GiB, [\d.]+ used\), rt heaps \d+ \(([\d.]+) GiB, [\d.]+ used\), '
                      rb'buf heaps \d+ \(([\d.]+) GiB, [\d.]+ used\), as heaps \d+ \(([\d.]+) GiB')
TEIL = re.compile(rb'[:,] ([a-z ]+) (-?\d+)(?= \(|[,;])')
GELADEN = 4             # Minuten nach dem Start: Bis dahin laedt die Welt, und die Vorraete fuellen sich
MINDESTENS = 10         # Minuten dazwischen. Kuerzer sagt es nichts
NENNEN = 300            # MB. Weniger schwankt auch so
AUSPACKEN = 2000        # MB je Sekunde, die macOS auspackt, was es eben erst zusammenpresste: ab da bremst es das Spiel. In fuenf Protokollen mit genug Speicher (5 h in der Welt) kam das in keiner Sekunde vor
KNAPP_S, KNAPP_TEIL, LANGSAMER = 60, .05, .9     # erst wenn es so viele Sekunden und so viel von der Zeit in der Welt waren und das Spiel darin so viel langsamer lief, ist es der Rede wert
KNAPP_IMMER = .8        # und ab so viel davon war es die ganze Zeit: Dann gibt es nichts zum Vergleichen
WEGGERAEUMT = .25       # so viel vom Speicher des Macs hatten andere Programme schon vor dem Start gepresst oder ausgelagert: Dann war er voll, auch wenn macOS gerade keinen Mangel meldet
NAMEN = {'title': 'the game itself', 'low': 'the game\'s program', 'our heap': 'HybridMac\'s own data', 'native heap': 'macOS and Metal within the game', 'translator': 'the translation to Apple\'s '
         'processor', 'stacks': 'stacks', 'high': 'Wine', 'other': 'other', 'rest': 'not known', 'outside': 'all but the graphics', 'textures': 'textures', 'targets': 'pictures the game draws into',
         'buffers': 'buffers on the graphics chip', 'rays': 'ray tracing', 'graphics': 'other graphics'}


class Speicher:
    def __init__(self):
        self.je = collections.defaultdict(lambda: collections.defaultdict(list))        # Minute -> Teil -> MB
        self.vorrat = None

    def zeile(self, z, minute):
        """`minute`: seit der ersten Zeile mit Uhrzeit, None = noch keine"""
        m = VORRAETE.search(z)
        if m:
            puffer, einzeln, texturen, ziele, pufferheime, strahlen = (1024*float(x) for x in m.groups())
            self.vorrat = dict(textures=einzeln+texturen, targets=ziele, buffers=puffer+pufferheime, rays=strahlen)
            return
        if minute is None:
            return
        m = AUFGABE.search(z)
        if m:
            alles, karte = map(float, m.groups())
            teile = dict(self.vorrat or {}, footprint=alles, outside=alles-karte)
            teile['graphics'] = karte-sum((self.vorrat or {}).values())
        elif z.startswith(POSTEN):
            teile = {n.strip().decode(): float(x) for n, x in TEIL.findall(z)}
            for n in ('footprint', 'graphics', 'of these pressed', 'pressed'):
                teile.pop(n, None)
        else:
            return
        for n, x in teile.items():
            self.je[minute][n].append(x)

    def ergebnis(self):
        """{} = zu kurz, sonst minutes, from_MB, to_MB und parts: was mehr oder weniger wurde, das meiste zuerst"""
        def bei(minuten, n):
            x = [y for m in minuten for y in self.je[m].get(n, ())]
            return statistics.median(x) if x else None
        minuten = sorted(m for m in self.je if m >= GELADEN and self.je[m].get('footprint'))
        if not minuten or minuten[-1]-minuten[0] < MINDESTENS:
            return {}
        vorn, hinten = [m for m in minuten if m <= minuten[0]+2], [m for m in minuten if m >= minuten[-1]-2]
        teile = {n: (bei(vorn, n), bei(hinten, n)) for n in {n for m in vorn for n in self.je[m]}}
        von, bis = teile.pop('footprint')
        if any(n in teile and None not in teile[n] for n in ('title', 'our heap')):
            teile.pop('outside', None)      # genauer steht es in den anderen
        teile = [dict(what=n, from_MB=round(a), to_MB=round(b)) for n, (a, b) in teile.items() if None not in (a, b)]
        return dict(minutes=minuten[-1]-minuten[0], from_MB=round(von), to_MB=round(bis), parts=sorted(teile, key=lambda t: (t['from_MB']-t['to_MB'], t['what'])))


def text(w):
    """Ein Satz fuer Menschen. '' = es wurde nicht mehr, oder die Sitzung war zu kurz"""
    mehr = w['to_MB']-w['from_MB'] if w else 0
    if mehr < NENNEN:
        return ''
    gross = [t for t in w['parts'] if t['to_MB']-t['from_MB'] >= max(100, mehr/10)][:3]
    return 'grew from %.1f to %.1f GB in %d minutes (%.0f MB a minute)%s' % (w['from_MB']/1024, w['to_MB']/1024, w['minutes'], mehr/w['minutes'], ', the most by '*bool(gross)+', '.join(
        '%s: +%d MB' % (NAMEN.get(t['what'], t['what']), t['to_MB']-t['from_MB']) for t in gross))


def knapp(ram, bilder, mac_gb=0):
    """{} = der Speicher des Macs reichte. Sonst wie viele Sekunden (seconds) von denen in der Welt (world_seconds) macOS staendig auspacken musste, wie schnell das Spiel darin lief (fps) und wie
    schnell sonst (other_fps, None = es war die ganze Zeit so), und was andere Programme beim Start schon fuellten. Mit 16 GB lief dasselbe Spiel auf demselben Mac mit 11,8 oder mit 7,0 Bildern je Sekunde, und wer das nur sah, hielt
    das neue Update fuer langsamer. `ram`: Zeilen aus ram.tsv, `bilder`: die aus der Welt (bericht.in_der_welt), `mac_gb`: wie viel Speicher der Mac hat"""
    enden, voll, davor = [], [], None
    for z in ram:
        t, mehr = int(z['monotonic_ns']), 0
        if davor and z.get('decompressed_B') and davor.get('decompressed_B'):
            mehr = (int(z['decompressed_B'])-int(davor['decompressed_B']))/2**20/max((t-int(davor['monotonic_ns']))/1e9, .5)
        enden.append(t)
        voll.append(mehr >= AUSPACKEN)
        davor = z
    zeit, n = [0., 0.], [0, 0]
    for b in bilder:
        i = bisect.bisect_left(enden, b[1])
        if i < len(voll):
            zeit[voll[i]] += b[2]/1000
            n[voll[i]] += 1
    immer = zeit[1] >= max(KNAPP_S, KNAPP_IMMER*sum(zeit))
    if not immer and (min(zeit) < KNAPP_S or zeit[1] < KNAPP_TEIL*sum(zeit) or n[1]/zeit[1] > LANGSAMER*n[0]/zeit[0]):
        return {}
    gb = lambda name: round(float(ram[0].get(name) or 0)/2**30, 1)
    weg = gb('compressor_B')+gb('swap_B')
    return dict(seconds=round(zeit[1]), world_seconds=round(sum(zeit)), fps=round(n[1]/zeit[1], 1), other_fps=None if immer else round(n[0]/zeit[0], 1),
                full_at_start=ram[0].get('pressure') not in ('1', '-1') or bool(mac_gb) and weg >= WEGGERAEUMT*mac_gb, compressed_at_start_GB=gb('compressor_B'), swap_at_start_GB=gb('swap_B'))


def halter_text(h):
    """Wer beim Start wie viel belegte (nebenbei.belegt_kurz), '' = macOS sagte es nicht"""
    arten = [(n, a) for n, a in ((h or {}).get('kinds') or {}).items() if a['GB'] >= .1]
    macos = ', '.join('%s %.1f' % x for x in sorted(((h or {}).get('macos') or {}).items(), key=lambda x: -x[1])[:4])
    return 'at the start other programs held %.1f GB, %.1f GB of it compressed or on the disk: %s' % (sum(a['GB'] for _, a in arten), sum(a['compressed_GB'] for _, a in arten), ', '.join(
        '%s %.1f GB%s' % (n, a['GB'], ' (%s)' % macos if n == 'macOS' and macos else ' (the largest %.1f)' % a['largest_GB'] if a['largest_GB'] < a['GB']-.05 else '') for n, a in arten)) if arten else ''


def knapp_dauer(w):
    return '%d of %d minutes' % (max(round(w['seconds']/60), 1), max(round(w['world_seconds']/60), 1))


def knapp_text(w):
    """Ein Satz fuer Menschen, '' = der Speicher des Macs reichte"""
    return 'ran short: for %s macOS had to make room all the time, and the game ran at %.1f FPS then%s%s' % (knapp_dauer(w), w['fps'], ', at %.1f in the rest' % w['other_fps'] if w['other_fps'] else '', (
        '. Other programs had filled it before the game started: %.1f GB compressed, %.1f GB moved to the disk' % (w['compressed_at_start_GB'], w['swap_at_start_GB']))*w['full_at_start']) if w else ''
