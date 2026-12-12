# Memory Saver — Blueprint

Status: v1 — UI direction LOCKED by Mike to docs/mockups/ (states.png + mockups.html). No code yet.

## What it is

A small Windows app, built in Rust, that frees **system RAM (DRAM)** — not VRAM —
by closing idle, low-priority background programs with one click.

## Product shape (locked by Mike)

- **Tiny window.** No settings maze, no dashboard.
- **One bar** showing consumed RAM in GB (e.g. "54.2 GB of 128 GB used").
- **One button: "Free up."** Click it → the bar visibly drops and the number
  updates to show how much was actually reclaimed.
- That's the whole UI. Details live behind right-click, not on the face.
- **Design reference (locked 12-12):** `docs/mockups/mockups.html` — state A resting window,
  state B post-free bar drop with ghost outline of the old level and a "−6.8 GB freed"
  pill, state C Preview list (Ready to close + Sacred rows). Dark charcoal #1b1d22,
  green-amber usage gradient, blue Free up button, Segoe UI. egui should match these.

## Core logic (three tiers)

1. **Sacred — never touched.** AI model lanes, VMs, Hermes gateway, anything
   Mike marks "sacred this" from a process's right-click menu. Whitelist is
   persistent and human-owned.
2. **Killable when idle.** Normal desktop apps that are sitting in RAM with no
   activity. Idle = low CPU over a window + no input focus + no recent window
   interaction. Network is NOT an idle signal (updaters chatter).
3. **Gray zone — never auto-killed.** System processes, browsers with many
   tabs, anything with unsaved-work risk. Listed in the report, left alone
   unless Mike picks it by hand.

## The trust story

- **Dry run first.** Before the first real close (and always available via
  right-click "Preview"), show exactly what would be closed and how many GB
  each one gives back. Trust is built by previewing, not by promising.
- **Closing = undo.** We close apps, we don't kill-with-lost-data where we can
  help it (graceful close request first, kill only if it ignores us). Reopening
  the app is the consolation prize; suspension is NOT an option — suspended
  processes still hold their RAM.
- **Honest numbers.** Windows already pages idle working sets out on its own,
  so "freeing" via EmptyWorkingSet alone is mostly theater. The real number is
  private bytes reclaimed by actually closing the app. We report that, not a
  flattering one.

## Tech sketch (Rust)

- `sysinfo` crate — process list, per-process memory (private working set).
- `windows` crate — graceful close (`CloseMainWindow` / WM_QUERYENDSESSION →
  WM_CLOSE), foreground/input-idle signals, `EmptyWorkingSet` for the
  post-close polish.
- UI: **egui** (immediate mode, trivially small window, easy animated bar —
  the drop is just a lerped value). Alternative if we want fancier polish:
  Slint. Decision deferred; egui until it isn't pretty enough.

## Milestones

1. **M1 — Watcher.** Small always-on-top-ish window, live consumed-GB bar. No actions. Just reads RAM correctly.
2. **M2 — Classifier.** Tier every running process sacred / killable-idle / gray. Right-click list view showing tiers + per-process GB. Zero actions yet.
3. **M3 — Preview.** "What would I close, and what would I get back?" report. Mike judges accuracy on his real machine for a few days.
4. **M4 — Free up.** The button. Graceful-close the killable-idle list, animate the bar drop, show GB reclaimed. Sacred tier provably never touched (log every decision).
5. **M5 — Trust polish.** "Sacred this" right-click, startup opt-in, per-app memory history ("Chrome ate 14 GB while you weren't looking").

Auto-freer (scheduled/idle-triggered) is explicitly **out of scope** until M5 has earned its keep.

## Open questions for Mike

- Bar = consumed vs. available? (Mike said "gigabytes consumed" — confirm the bar fills as it's used, drops when freed.)
- Minimum reclaim threshold: skip closing apps that free less than ~0.5 GB? (Avoids churn for pennies.)
- Startup behavior: tray-only, or window shown?
