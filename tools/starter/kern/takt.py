# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Takt, Auslastung und Leistung der Grafikkarte, einmal je Aufruf. Quelle ist IOReport, dieselbe wie bei powermetrics, aber
nur lesend und ohne Kennwort. Kennt ein Mac die Namen nicht, fehlen die Werte einfach. Die Leistung der CPU steht dort nur
fuer den Systemverwalter, darum nimmt monitor.py dafuer die Zaehler des Spiels selbst."""
import ctypes as c
import plistlib
import struct
import subprocess as sp
import time

P, UTF8 = c.c_void_p, 0x08000100
SPALTEN = ('gpu_mhz', 'gpu_active_pct', 'gpu_W')


def _fn(lib, name, wert, *arten):
    f = getattr(lib, name)
    f.restype, f.argtypes = wert, list(arten)
    return f


def _takte():
    """Taktstufen der Grafikkarte in MHz, aus der Tafel, die macOS selbst fuehrt."""
    t = plistlib.loads(sp.check_output(['/usr/sbin/ioreg', '-ar', '-n', 'pmgr', '-l', '-d', '1'], timeout=10))
    v = next(x['voltage-states9'] for x in t if isinstance(x.get('voltage-states9'), bytes))
    q = struct.unpack('<%dI' % (len(v)//4), v)
    return [round(q[i]/1e6) for i in range(0, len(q), 2)]


class Takt:
    def __init__(self):
        cf = c.CDLL('/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation')
        io = c.CDLL('/usr/lib/libIOReport.dylib')
        neu = _fn(cf, 'CFStringCreateWithCString', P, P, c.c_char_p, c.c_uint32)
        self.hol = _fn(cf, 'CFStringGetCString', c.c_bool, P, c.c_char_p, c.c_long, c.c_uint32)
        self.menge = _fn(cf, 'CFArrayGetCount', c.c_long, P)
        self.stelle = _fn(cf, 'CFArrayGetValueAtIndex', P, P, c.c_long)
        self.wert = _fn(cf, 'CFDictionaryGetValue', P, P, P)
        self.frei = _fn(cf, 'CFRelease', None, P)
        kanaele = _fn(io, 'IOReportCopyChannelsInGroup', P, P, P, c.c_uint64, c.c_uint64, c.c_uint64)
        dazu = _fn(io, 'IOReportMergeChannels', None, P, P, P)
        melden = _fn(io, 'IOReportCreateSubscription', P, P, P, c.POINTER(P), c.c_uint64, P)
        self.probe = _fn(io, 'IOReportCreateSamples', P, P, P, P)
        self.minus = _fn(io, 'IOReportCreateSamplesDelta', P, P, P, P)
        self.gruppe = _fn(io, 'IOReportChannelGetGroup', P, P)
        self.name = _fn(io, 'IOReportChannelGetChannelName', P, P)
        self.einheit = _fn(io, 'IOReportChannelGetUnitLabel', P, P)
        self.stufen = _fn(io, 'IOReportStateGetCount', c.c_int, P)
        self.stufe = _fn(io, 'IOReportStateGetNameForIndex', P, P, c.c_int)
        self.dauer = _fn(io, 'IOReportStateGetResidency', c.c_int64, P, c.c_int)
        self.zahl = _fn(io, 'IOReportSimpleGetIntegerValue', c.c_int64, P, c.c_int)
        self.mhz = _takte()
        self.schluessel = neu(None, b'IOReportChannels', UTF8)
        a, b = (kanaele(neu(None, g, UTF8), None, 0, 0, 0) for g in (b'GPU Stats', b'Energy Model'))
        if not a or not b:
            raise OSError('IOReport')
        dazu(a, b, None)
        self.abo = P()
        self.h = melden(None, a, c.byref(self.abo), 0, None)
        if not self.h:
            raise OSError('IOReport')
        self.alt, self.t = self.probe(self.h, self.abo, None), time.monotonic()

    def text(self, p):
        b = c.create_string_buffer(200)
        return b.value.decode('utf-8', 'replace').strip() if p and self.hol(p, b, 200, UTF8) else ''

    def lesen(self):
        """Werte seit dem letzten Aufruf, in der Reihenfolge von SPALTEN. Was fehlt, ist ''."""
        jetzt, t = self.probe(self.h, self.abo, None), time.monotonic()
        d, dt = self.minus(self.alt, jetzt, None), max(t-self.t, 1e-3)
        self.frei(self.alt)
        self.alt, self.t = jetzt, t
        aus, liste = {}, self.wert(d, self.schluessel)
        for i in range(self.menge(liste)):
            x = self.stelle(liste, i)
            name = self.text(self.name(x))
            if name == 'GPU Energy' and self.text(self.gruppe(x)) == 'Energy Model':
                faktor = {'mJ': 1e-3, 'uJ': 1e-6, 'nJ': 1e-9}.get(self.text(self.einheit(x)), 1e-3)
                aus['gpu_W'] = round(self.zahl(x, 0)*faktor/dt, 2)
            elif name == 'GPUPH':
                zeit = {self.text(self.stufe(x, j)): self.dauer(x, j) for j in range(self.stufen(x))}
                an = {int(k[1:]): v for k, v in zeit.items() if k[:1] == 'P' and k[1:].isdigit() and v > 0}
                summe = sum(an.values())
                aus['gpu_active_pct'] = round(100*summe/(sum(zeit.values()) or 1), 1)
                aus['gpu_mhz'] = round(sum(self.mhz[min(k, len(self.mhz)-1)]*v for k, v in an.items())/summe) if summe else 0
        self.frei(d)
        return [aus.get(n, '') for n in SPALTEN]
