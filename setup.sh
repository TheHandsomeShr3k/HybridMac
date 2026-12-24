#!/bin/zsh
# WinMac Hybrid is set up by Start.command, or in a terminal by
#
#   ./setup.sh            the same as ./Start.command setup
#
# (tools/einrichten/README.md). It asks before every download and says what, from where and how big. The original
# WinMac's setup.sh installed and loaded things without asking and built into target/; this fork builds outside of the
# repository, one folder for each version.
cd "${0:A:h}" || exit 1
exec ./Start.command setup "$@"
