# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Einmal je Mac: Wer in einer frueheren Fassung "Xbox" gewaehlt hat, kommt auf "Controller". Damals nahm der direkte Weg nur einen DualSense, und der Leitfaden
riet fuer jeden anderen zu "Xbox", dem Weg ueber Wine. Heute nimmt der direkte Weg jeden Controller, den macOS kennt (umgebung.py), und "Xbox" heisst "Controller
through Wine". Die Kennungen in auswahl.json sind die alten geblieben: Ob ein "xbox" noch von damals ist, sagt darum nur der Merker."""
import os

SATZ = ('Your choice "Xbox" is now "Controller". It takes every controller that macOS knows. If yours does not work that way, choose "Controller through Wine", '
        'that is the old way.')
NUR_DUALSENSE = 'This version takes a DualSense only. For another one choose "Controller through Wine", or run Setup once.'


def aelter(lage):
    """Dieser Starter, aber noch ein aelteres Programm: nach dem Update mit "Later", oder nach "Go back to previous version". Das nimmt mit "Controller" allein
    einen DualSense. Wer damals "Xbox" gewaehlt hat, verloere hier seinen Controller, also wartet der Umstieg, bis das neue Programm benutzt wird."""
    return lage.einmal('nur_dualsense', lage.orte.hybrid.nur_dualsense)


def merker(orte):
    """Eine leere Datei neben auswahl.json und nicht darin, aus demselben Grund wie in tasten.py. Sie entsteht, sobald diese Fassung eine Auswahl speichert:
    Ein "xbox" hat danach jemand als "Controller through Wine" gewaehlt, und dabei bleibt es."""
    return orte.ordner/'controller-umgestellt'


def gelesen(lage, wunsch):
    """Die gespeicherte Auswahl, so wie sie heute gilt. Geschrieben wird hier nichts, darum steht SATZ da, bis jemand startet oder etwas einstellt."""
    lage.umgestellt = wunsch['controller'] == 'xbox' and not aelter(lage) and not merker(lage.orte).exists() and os.access(lage.orte.ordner, os.W_OK)
    return dict(wunsch, controller='dualsense') if lage.umgestellt else wunsch


def festhalten(lage):
    """Gleich bevor die Auswahl gespeichert wird. Falsch: Der Merker laesst sich nicht schreiben, also bleibt es beim alten "xbox". Sonst kaeme der Umstieg bei
    jedem Start wieder, auch wenn jemand laengst selbst "Controller through Wine" gewaehlt hat."""
    if aelter(lage):
        return True         # ohne Merker: Der Umstieg kommt noch
    try:
        merker(lage.orte).touch()
        return True
    except OSError:
        umsonst, lage.umgestellt = lage.umgestellt, False
        return not umsonst


def saetze(lage, wunsch):
    """Im Terminal steht er bei den anderen, im Fenster gleich unter der Option (fenster.py): "Good to know" liegt dort unter dem Rand."""
    return [SATZ] if lage.umgestellt and wunsch['controller'] == 'dualsense' else []
