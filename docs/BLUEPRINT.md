# Memory Saver — Blueprint

Status: **v0.4 IN PRODUCTION** (12-13). Card + borderless preview + AGGRESSIVE + EMERGENCY lever shipped and used daily on a 128 GB box; real measured pull: 37 procs / 3.1 GB in one click. History below is the design record.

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


## Requirements pass v1 — idle rules & sacred list (draft for Mike)

### Idle detection (all signals AND-ed; a process is "idle" only if ALL hold)

- **No user focus.** Not the foreground window, and hasn't been foreground in
  the last 10 minutes (tracked via `GetForegroundWindow` + last-focus timestamp).
- **Low CPU.** Average under two percent over a rolling five-minute window.
  Spikes are smoothed; a burst doesn't reset idle, only sustained activity does.
- **No visible window OR minimized.** A process with a normal/restored window on
  screen is never idle. Minimized-to-tray counts as idle-capable.
- **No pending dialog.** Skip any process owning a modal/message box (update
  prompt waiting on Mike must not get closed into oblivion).
- **NOT network.** Deliberately excluded — updaters and sync clients chatter
  forever; network activity is noise, not activity.
- **Unsaved-work guard.** Before closing, send the graceful close request first;
  if the app refuses to die within five seconds (save dialog appeared), give up
  on it and mark it gray-zone for this run. We never force-kill past a save prompt.

### Sacred list — default deny-list of targets (never auto-closed)

Seeded from Mike's actual fleet, matched by process name AND parent-chain:

| Tier | Matches | Why |
|---|---|---|
| Sacred | `strata*`, `llama*`, anything under the lane dirs (`C:\AI\lane27b`, `C:\AI\llama2070`), ComfyUI/`python.exe` whose command line contains a GPU-serving flag | model lanes; a restart costs minutes + VRAM churn |
| Sacred | VM worker processes (`vnc-vm\*`, `vm_drive.py` parents, hypervisor guests) | work-VM remote sessions (per-company policy: no AI in guest) must not be broken |
| Sacred | Hermes gateway/voice stack (`main.py gateway`, voice engines on 8400/8411/8413/8414), `Hermes.exe` desktop | the app running the show |
| Sacred | audio/mic chain (voice node, Scarlett stack) | live-voice input dies silently otherwise |
| System floor | every process owned by SERVICES / Session 0 / protected system PIDs (csrss, wininit, smss, services, svchost-under-system) | never a target, period |
| Gray zone | browsers with more than N tabs open, office apps with modified docs, anything with unsaved-work risk | listed in Preview, needs Mike's hand-pick |

- **Mike owns the list.** Right-click any process → "sacred this" / "unmark".
  Stored as plain-text TOML (`sacred.toml`) in the app data dir, human-editable,
  patterns by name or path prefix. Sacred beats everything: no rule may close a
  sacred match even if it looks idle.

### Free-up run rules

- Memory Saver's own processes are filtered out of every list entirely (locked 12-12).
- Only killable-idle tier, sorted biggest-memory-first (max GB per click).
- Skip anything that would free under 0.5 GB unless Mike opts in (no churn for pennies).
- Every decision logged: closed / skipped-busy / skipped-sacred / refused-close, with GB.
- Cap per run: close at most 12 apps (sane undo surface).

### Decisions locked (12-12, Mike via voice)

1. **Ten-minute no-focus window: approved as-is.** Five-minute CPU smoothing too.
2. **Default sacred list: approved**, with the right-click "sacred this" manager
   toggle as the standing escape hatch for anything not seeded (GoDot, backup
   jobs, whatever shows up later).
3. **Self-invisibility: yes.** Memory Saver's own processes (`saverd` + UI) never
   appear in its process list or Preview — implicitly sacred, can't be marked,
   can't be closed by itself.


## Architecture sketch v1

Two processes, deliberately split:

- **`saverd` (background core, no UI).** A small Rust service that samples every
  process once per second (CPU delta via `GetProcessTimes`, window state,
  foreground changes), maintains the rolling five-minute CPU average and
  last-focus timestamps, classifies into sacred / killable-idle / gray, keeps a
  decision log, and executes close requests. Owns all Windows API contact
  (`windows` crate). Started on logon; restart-safe (state rebuilt from samples
  in under five minutes, sacred list is durable on disk).
- **`memory-saver-ui` (egui window).** Dumb and pretty: reads current consumed
  RAM + the classifier's ranked list over a local named pipe / shared memory,
  renders mockup state A/B/C, sends "free up" and right-click commands to the
  daemon. The UI can die anytime; freeing keeps working (and vice versa).

Why split: the sampler needs uptime the window doesn't have, tray-minimize
never pauses classification, and the risky Win32 surface stays in one auditable
binary. Milestone M1 is just the UI reading RAM directly — daemon arrives at M3.

Data flow: sampler ring buffer (per-process, 5 min) → classifier (rules from
requirements pass) → ranked candidates → pipe → UI. Reverse: commands
(free-up, sacred-toggle, preview) → daemon → close sequence → measured delta →
bar-drop animation.

Memory metric of record: **private bytes** per process (`GetProcessMemoryInfo`),
summed against GlobalMemoryStatusEx consumed for the bar — honest, matches what
closing actually reclaims.


## Milestones

1. **M1 — Watcher.** Small always-on-top-ish window, live consumed-GB bar. No actions. Just reads RAM correctly.
2. **M2 — Classifier.** Tier every running process sacred / killable-idle / gray. Right-click list view showing tiers + per-process GB. Zero actions yet.
3. **M3 — Preview.** "What would I close, and what would I get back?" report. Mike judges accuracy on his real machine for a few days.
4. **M4 — Free up.** The button. Graceful-close the killable-idle list, animate the bar drop, show GB reclaimed. Sacred tier provably never touched (log every decision).
5. **M5 — Trust polish.** "Sacred this" right-click, startup opt-in, per-app memory history ("Chrome ate 14 GB while you weren't looking").

Auto-freer (scheduled/idle-triggered) is explicitly **out of scope** until M5 has earned its keep.

### Scope decisions (12-13, Mike)

- M2 + M3 shipped in one pass: the preview viewport IS the report (group headers carry "N procs · X GB").
- M4 shipped: WM_CLOSE the idle tier, 0.5 GB floor with second-click force, FREEUP lines in decisions.log, eased bar drop.
- **v0.4**: preview went borderless (custom title, ✕, drag, re-pin beside card, 1 fps self-tick) with larger text, and the **EMERGENCY lever** — two-click arm/fire closing ALL non-Sacred incl. headless (WM_CLOSE windowed / TerminateProcess headless), 5 s auto-disarm. This supersedes the "headless stays untouched" drop for the emergency path only; normal Free up keeps the no-window rule.
- **AGGRESSIVE mode** (preview checkbox, persisted): also close *windowed* Gray apps unfocused past the idle line, busy or not. This is the only cleaning tier we ship — measured ceiling ~2-3 GB safe on this box.
- **Dropped for safety** (Mike 12-13): headless service stopping (ASUS/Logi/Adobe ~1.9 GB — needs SCM-stop semantics, no window to close) and "pause the AI lane" one-click. Both stay ideas; the lane number may still appear report-only in M5 polish, nothing more.
- Idle CPU test uses an EMA-smoothed percent — instant cpu flickers on periodic browser/agent work; blue must mean SUSTAINED quiet.

## UI open questions (answered 12-12)

- Bar = consumed vs. available? (Mike said "gigabytes consumed" — confirm the bar fills as it's used, drops when freed.)
- Minimum reclaim threshold: skip closing apps that free less than ~0.5 GB? (Avoids churn for pennies.)
- Startup behavior: tray-only, or window shown?
