# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""On which graphics chips does the game use the list of ueberlappung.py? The starter asks this before it takes one, and the workshop before it makes
one, so nobody waits for a list that stays unused. Whoever takes a family out of here turns the list on there: the next "Make native" makes it then.
It has a file of its own because every change to ueberlappung.py makes the list again on every Mac."""
NOT_YET = (1009,)       # M3 and M4: the graphics chip of some of these Macs hangs in the game, and nobody has played with the list there


def used(family):
    return family not in NOT_YET
