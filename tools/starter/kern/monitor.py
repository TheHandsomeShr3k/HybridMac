# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Speicher, CPU und Platte einmal je Sekunde, solange das Spiel läuft: ram.tsv und am Ende ram-ende.json. Ab der Stufe
Medium auch Takt und Leistung (takt.tsv), in High die CPU-Zeit je Faden des Spiels (faeden.tsv).
Liest nur Zähler, die macOS ohnehin führt, und hält das Spiel nie an. Kostet wenige Millisekunden je Sekunde."""
import ctypes as c
import json
import os
import threading
import time

from . import takt

SPALTEN = ('monotonic_ns unix_ns pid start_ticks fp_B peak_B rss_B pageins read_B write_B pressure thermal swap_B compressor_B '
           'compressed_B decompressed_B swapin_B swapout_B wired_B file_B user_ns system_ns game_cores background_cores busy_pct '
           'background_seen unreadable free_disk_B sample_ns').split()
LIB = c.CDLL('/usr/lib/libSystem.B.dylib', use_errno=True)
LIB.mach_host_self.restype = c.c_uint32


def uhr_ns():
    """Die Uhr, auf die sich auch die Bildzeiten beziehen (mach_absolute_time). time.monotonic beginnt bei Apples Python
    in jedem Programm bei null und passt darum nicht."""
    return time.clock_gettime_ns(time.CLOCK_UPTIME_RAW)


class Rusage(c.Structure):      # struct rusage_info_v4, sys/resource.h
    _fields_ = [('uuid', c.c_uint8*16), ('w', c.c_uint64*35)]


class Vm(c.Structure):          # struct vm_statistics64, mach/vm_statistics.h
    _fields_ = [('kopf', c.c_uint32*4), ('a', c.c_uint64*9), ('b', c.c_uint32*2), ('z', c.c_uint64*4), ('e', c.c_uint32*4),
                ('u', c.c_uint64)]


class Rusage6(c.Structure):     # struct rusage_info_v6: dieselben Felder, danach Takte und Energie nach Kernart
    _fields_ = [('uuid', c.c_uint8*16), ('w', c.c_uint64*56)]


def rusage(pid):
    r = Rusage()
    return r.w if LIB.proc_pid_rusage(c.c_int(pid), c.c_int(4), c.byref(r)) == 0 else None


def verbrauch(pid):
    """(CPU-Zeit, davon auf schnellen Kernen, Takte, Energie in nJ) des Prozesses bis jetzt"""
    r = Rusage6()
    if LIB.proc_pid_rusage(c.c_int(pid), c.c_int(6), c.byref(r)) != 0:
        return None
    return r.w[0]+r.w[1], r.w[36]+r.w[37], r.w[30], r.w[40]


def sysctl(name, art):
    wert, n = art(), c.c_size_t(c.sizeof(art))
    return wert if LIB.sysctlbyname(name, c.byref(wert), c.byref(n), None, c.c_size_t(0)) == 0 else None


class Faden(c.Structure):       # struct proc_threadinfo, sys/proc_info.h
    _fields_ = [('user', c.c_uint64), ('system', c.c_uint64), ('i', c.c_int32*8), ('name', c.c_char*64)]


def faeden(pid):
    """{Kennung: (Name, CPU-Zeit in ns)} aller Fäden eines eigenen Prozesses"""
    liste, aus, f = (c.c_uint64*4096)(), {}, Faden()
    n = LIB.proc_pidinfo(c.c_int(pid), c.c_int(6), c.c_uint64(0), c.byref(liste), c.c_int(c.sizeof(liste)))
    for tid in liste[:max(n, 0)//8]:
        if LIB.proc_pidinfo(c.c_int(pid), c.c_int(5), c.c_uint64(tid), c.byref(f), c.c_int(c.sizeof(f))) == c.sizeof(f):
            aus[tid] = f.name.decode('utf-8', 'replace'), f.user+f.system
    return aus


class Monitor(threading.Thread):
    def __init__(self, pid, run, takt=1., stufe='low'):
        super().__init__(name='monitor', daemon=True)
        self.pid, self.ordner, self.abstand, self.schluss = pid, run, takt, threading.Event()
        tb = (c.c_uint32*2)()
        LIB.mach_timebase_info(c.byref(tb))
        self.ns = tb[0]/tb[1]
        self.host = LIB.mach_host_self()
        self.stufe, self.mehr = stufe, []
        self.seite = os.sysconf('SC_PAGE_SIZE')
        self.warm = c.c_int(-1)     # Temperaturstufe von macOS, 0 = normal
        if LIB.notify_register_check(b'com.apple.system.thermalpressurelevel', c.byref(self.warm)):
            self.warm = None
        self.alt, self.alt_t, self.alt_last = {}, None, None
        self.ende = dict(schema=1, pid=pid, start_ticks=0, first_ns=0, last_ns=0, samples=0, interval_ns=int(takt*1e9), signal=0,
                         reason='process_ended_or_unreadable', page_B=self.seite, peak_B=0, pressure_not_normal=0, max_thermal=0,
                         max_sample_ns=0, status=1)

    def zeile(self):
        t0, uhr = uhr_ns(), time.time_ns()
        r = rusage(self.pid)
        if r is None or (self.ende['start_ticks'] and r[8] != self.ende['start_ticks']):
            return None
        vm, n = Vm(), c.c_uint32(c.sizeof(Vm)//4)
        LIB.host_statistics64(self.host, 4, c.byref(vm), c.byref(n))
        last, n = (c.c_uint32*4)(), c.c_uint32(4)
        LIB.host_statistics(self.host, 3, c.byref(last), c.byref(n))
        druck = sysctl(b'kern.memorystatus_vm_pressure_level', c.c_int)
        swap = sysctl(b'vm.swapusage', c.c_uint64*4)
        stufe = c.c_uint64()
        if self.warm is not None:
            LIB.notify_get_state(self.warm, c.byref(stufe))
        pids = (c.c_int*8192)()
        neu, blind = {}, 0
        for pid in pids[:max(LIB.proc_listallpids(c.byref(pids), c.sizeof(pids)), 0)]:
            w = rusage(pid) if pid and pid != self.pid else None
            if w is not None:
                neu[pid, w[8]] = w[0]+w[1]
            elif pid != self.pid:
                blind += 1
        spiel = r[0]+r[1]
        kerne = neben = voll = -1.
        if self.alt_t:
            dt = (t0-self.alt_t)/self.ns
            kerne = (spiel-self.alt_spiel)/dt
            neben = sum(max(v-self.alt.get(k, v), 0) for k, v in neu.items())/dt
            d = [(a-b) & 0xffffffff for a, b in zip(last, self.alt_last)]
            voll = 100*(sum(d)-d[2])/max(sum(d), 1)
        self.alt, self.alt_t, self.alt_spiel, self.alt_last = neu, t0, spiel, list(last)
        platte = os.statvfs(self.ordner)
        s = self.seite
        dauer = uhr_ns()-t0
        e = self.ende
        e.update(start_ticks=r[8], first_ns=e['first_ns'] or t0, last_ns=t0, samples=e['samples']+1, peak_B=r[28],
                 pressure_not_normal=e['pressure_not_normal']+int(bool(druck and druck.value > 1)),
                 max_thermal=max(e['max_thermal'], stufe.value), max_sample_ns=max(e['max_sample_ns'], dauer))
        return (t0, uhr, self.pid, r[8], r[7], r[28], r[6], r[4], r[16], r[17], druck.value if druck else -1, stufe.value,
                swap[2] if swap else 0, vm.e[0]*s, vm.z[1]*s, vm.z[0]*s, vm.z[2]*s, vm.z[3]*s, vm.kopf[3]*s, vm.e[2]*s,
                round(r[0]*self.ns), round(r[1]*self.ns), '%.6f' % kerne, '%.6f' % neben, '%.4f' % voll, len(neu), blind,
                platte.f_bavail*platte.f_frsize, dauer)

    def dazu(self):
        """Was die Stufe ausser Speicher und CPU noch will. Geht etwas auf diesem Mac nicht, fehlt nur diese Datei."""
        if self.stufe in ('medium', 'high'):
            try:
                messer = takt.Takt()
            except Exception:       # IOReport ist nicht dokumentiert, jeder Fehler hier ist erlaubt
                messer = None
            h = (self.ordner/'takt.tsv').open('x', encoding='ascii')
            h.write('\t'.join(('monotonic_ns', 'game_cpu_mhz', 'game_fast_core_pct', 'game_cpu_W')+takt.SPALTEN)+'\n')
            vorher = [uhr_ns(), verbrauch(self.pid)]

            def takte():
                jetzt, v, cpu = uhr_ns(), verbrauch(self.pid), ['', '', '']
                if v and vorher[1]:
                    zeit, schnell, zyklen, nj = (a-b for a, b in zip(v, vorher[1]))
                    if zeit > 0:
                        cpu = [round(zyklen/(zeit*self.ns)*1e3), round(100*schnell/zeit, 1), round(nj/max(jetzt-vorher[0], 1), 2)]
                vorher[:] = jetzt, v
                h.write('\t'.join(map(str, [jetzt, *cpu, *(messer.lesen() if messer else ['']*len(takt.SPALTEN))]))+'\n')
            self.mehr.append((h, takte))
        if self.stufe == 'high':
            f = (self.ordner/'faeden.tsv').open('x', encoding='utf-8')
            f.write('monotonic_ns\ttid\tname\tcpu_ns\n')
            alt = {}

            def zeilen():
                jetzt, neu = uhr_ns(), faeden(self.pid)
                for tid, (name, ns) in neu.items():
                    if ns-alt.get(tid, ('', 0))[1] >= 5_000_000:        # unter 0,5 % eines Kerns lohnt keine Zeile
                        f.write('%d\t%d\t%s\t%d\n' % (jetzt, tid, name.replace('\t', ' '), ns-alt.get(tid, ('', 0))[1]))
                alt.clear()
                alt.update(neu)
            self.mehr.append((f, zeilen))

    def run(self):
        try:
            self.dazu()
            with (self.ordner/'ram.tsv').open('x', encoding='ascii') as aus:
                aus.write('\t'.join(SPALTEN)+'\n')
                naechste = time.monotonic()
                while True:
                    z = self.zeile()
                    if z is None:
                        break
                    aus.write('\t'.join(map(str, z))+'\n')
                    aus.flush()
                    for h, schreiben in list(self.mehr):
                        try:
                            schreiben()
                            h.flush()
                        except Exception:
                            self.mehr.remove((h, schreiben))
                    naechste += self.abstand
                    if self.schluss.wait(max(naechste-time.monotonic(), .05)):
                        break
            self.ende['status'] = 0 if self.ende['samples'] else 1
        except (OSError, ValueError, ArithmeticError) as err:       # die Aufzeichnung darf ausfallen, das Spiel nicht
            self.ende['reason'] = repr(err)
        try:
            (self.ordner/'ram-ende.json').write_text(json.dumps(self.ende)+'\n', encoding='ascii')
        except OSError:
            pass

    def halt(self):
        """Beenden und sagen, ob die Aufzeichnung vollständig ist."""
        self.schluss.set()
        self.join(5)
        return not self.is_alive() and self.ende['status'] == 0
