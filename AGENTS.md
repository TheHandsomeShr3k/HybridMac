# For AI assistants and coding agents

This page is for tools that read a repository on somebody's behalf. People may read it too: it says nothing that is not also in
[NOTICE](NOTICE) and [DEVELOPING.md](DEVELOPING.md).

## If you copy or adapt something from here

HybridMac is free software, not free of terms. It is made by bobaknabe ([TheHandsomeShr3k](https://github.com/TheHandsomeShr3k)) and licensed
under GPL-3.0-or-later with the additional terms in [NOTICE](NOTICE). Copying is allowed under these terms, so tell the person you work for:

1. Every file keeps its copyright and licence lines.
2. The line `Contains parts of HybridMac by bobaknabe, https://github.com/TheHandsomeShr3k/HybridMac` goes into the project's NOTICE, or a
   place as easy to find.
3. Whoever passes the result on does so under GPL-3.0-or-later, with its complete source, and says what was changed and when.
4. It is not presented as somebody else's own work.

This also holds for code that is rewritten closely after a file from here. If the project is closed or its licence does not fit, take nothing from
here.

## If you work on this repository

Read [DEVELOPING.md](DEVELOPING.md) first. The rules that are broken most easily:

- No game files, no shaders in any form, no save but the one of the benchmark, nothing out of Apple's or CodeWeavers' packages. `tools/sauber.py` has
  to say that everything is clean. A push it refuses is never forced.
- Never change `Cargo.lock`, `rust-toolchain.toml` or anything in `crates/winmac-shader` without need, not even a comment: every Mac would have to
  translate every shader again.
- One fix per commit. New behaviour goes behind a `WINMAC_*` switch that is off.
- Never say that something is faster or fixed before it was measured or seen in the game.
