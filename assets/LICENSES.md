# Asset licenses (docs/03-building.md rule 4)

Every asset source file in `assets/` is listed here with its license.
Generated binaries (`msg-*.bin`, `*.png` previews, `*.glf`, `*.gli`,
`*.glstr`) are **not** committed — `cargo xtask assets` builds them from
these sources deterministically (docs/03-building.md).

| File | License | Origin |
|---|---|---|
| `fonts/msg-glyphs.txt` | CC0-1.0 | GhostLoom original hand-drawn pixel glyphs (clean-room, designed for the baked window message; no external font) |
| `strings/window-message.txt` | CC0-1.0 | GhostLoom original (message text per docs/02-components.md) |
| `fonts/noto/NotoSansArabic.ttf` | OFL-1.1 | Noto Sans Arabic (variable), Google/notofonts — vendored from [google/fonts](https://github.com/google/fonts/tree/main/ofl/notosansarabic); first third-party asset |
| `fonts/noto/OFL.txt` | OFL-1.1 | The font's license text, kept verbatim alongside the font |
