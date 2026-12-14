## v0.4.3 — un-pin & the tray

Mike noticed you could pin things but couldn't *un*-pin them. Fixed, plus the app now tucks itself away.

- **📌 Un-pin**: pinned rows carry a clickable pin at the end of the row. Click it and the pin override is dropped entirely — the row falls back to whatever its automatic category is. Clicking the tier badge of a pinned row un-pins too (net-zero round trip instead of flipping sides).
- **— Minimize to system tray** (button left of the ✕): the card — and the preview, if it was open — hides into the notification area, gauge icon included. Left-click the icon to bring everything back exactly as it was; right-click for an Open / Quit menu. The daemon keeps freeing memory the whole time it's out of sight.
- Hand-rolled `Shell_NotifyIcon` (windows-rs was already a dependency): no new crates, exe still ~4.7 MB, still 100% local.
- 4 new unit tests covering the pin / un-pin matrix.

Asset: `memory-saver.exe` — release build, Windows 11 x64/ARM64-emulated, no installer.
