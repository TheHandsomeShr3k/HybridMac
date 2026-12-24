#!/bin/zsh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
# Opened by the button "Setup…" in the window: Setup asks its questions in Terminal. The same as: ./Start.command setup
cd "${0:A:h:h:h}" || exit 1
./Start.command setup
print "\nYou can close this window and go back to WinMac Hybrid."
