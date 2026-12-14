<p align="left"><img src="docs/logo.png" alt="Memory Saver logo" width="72" height="72" align="left" hspace="12"/>

# Memory Saver
</p>

<p align="center">
  <img src="docs/screens/hero.png" width="840" alt="Memory Saver card and process-tier preview"/>
</p>

**RAM that gives itself back — without murdering the app you're actually using.**

A tiny always-on-top card for Windows that closes the apps you've *stopped* using, keeps the ones you care about untouchable, and shows its receipts after every click. One exe, no installer, no service, no telemetry, no network calls. Built in Rust with egui.

![platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-2f81f7) ![stack](https://img.shields.io/badge/built%20with-Rust%20%2B%20egui-dea584) ![offline](https://img.shields.io/badge/network-zero%20calls-2ea44f)

## The problem with memory managers

Task Manager is a power tool with no seatbelt: it will happily let you kill the thing you were about to need. Most "RAM cleaners" either overpromise (they're just `EmptyWorkingSet` with a logo) or underdeliver (they close *everything*, including your life).

Memory Saver is built on one bet:

> **An app you haven't touched in ten minutes is not load-bearing.**

Everything else in the tool is a guardrail around that one idea.

## How it thinks

Every process on your machine gets sorted into a tier, every second:

| Tier | Who | What happens |
|---|---|---|
| 🟢 **Sacred** | Windows itself + your AI/dev stack — and anything *you* pin | Never closed. Not even in an emergency. |
| 🔵 **Not idle** | The window you're in right now, anything recently focused or actively working | Off-limits |
| ⚪ **Idle** | No focus, no input, quiet CPU for 10+ minutes | The target — closed politely |

The rules that make it safe to click:

- **Your foreground app is never a target.** Typing into it = it's alive.
- **"Idle" is a measurement, not a guess** — last focus, last input, and a CPU moving average per process.
- **Windowed apps get `WM_CLOSE`, never a kill.** Unsaved work survives the sweep; apps shut down the way closing a window does.
- **Process younger than 10 seconds is protected** — even from your own click. No restart loops.
- **No window? Don't touch.** Background and headless processes are reported but never killed by the normal button — by design.
- **If it would free less than a gig, it says so** and only acts when you click a second time.

## What you get

- **The card** — borderless, rounded, always on top, drags from anywhere. Live RAM gauge, honest footer text, and one blue **Free up** button.
- **AGGRESSIVE mode** — widens the net: idle windowed apps get closed even when their CPU looks busy.
- **The preview** — right-click the card for a borderless census panel: every process, tiered, grouped, sized. Pin any app with one click on its tier badge, and it remembers — the 📌 (or a second click) un-pins and lets the row drop back to whatever the rules say.
- **The EMERGENCY lever** — two-click arm/fire that closes *all* non-Sacred processes, headless ones included. Graceful close for windowed apps, termination for the rest.
- **Receipts, always** — every close is logged with name, size, and method. Silence is not an option in this UI.
- **A place in the tray** — the **—** button next to the ✕ hides the whole app into the notification area. The daemon keeps freeing memory in the background; click the gauge icon to bring the windows back, right-click for Open / Quit.

<p>
  <img src="docs/screens/card.png" width="340" alt="The Memory Saver card"/>
  <img src="docs/screens/preview.png" width="340" alt="The borderless process-tier preview"/>
</p>

## The emergency lever

Sometimes the polite rules aren't the moment. The red button in the preview closes everything that isn't Sacred — the last measured pull cleared **37 processes and 3.1 GB in one click**, Chrome's headless swarm, tray residents, and respawned service helpers included.

It arms on the first click (turns bright red, counts down silently), fires on the second, and auto-disarms after 5 seconds so a stray double-click never takes your machine apart by surprise. Sacred never burns: your editor, your chat, and your AI stack stay standing while it sweeps.

## Try it

Grab `memory-saver.exe` from [Releases](https://github.com/Mike61704/memory-saver/releases), run it, done. The card appears; right-click it for the preview; **—** minimizes to the system tray; the ✕ quits. Nothing installs, nothing lingers.

Build from source:

```
cargo build --release
# → target/release/memory-saver.exe  (~4 MB, no dependencies to install)
```

## Privacy

100% local. It reads your process table and writes plain-text logs — that's the entire list of things it can do. State and history live in `%APPDATA%\memory-saver\` (`decisions.log`, `clicks.log`, saved overrides). Delete the folder and it forgets everything.

## FAQ

**Why are there still 8 `chrome.exe` after I click Free up?**
They're windowless background helpers with no visible window, and "no window, don't touch" is a deliberate rule — blind-killing headless helpers is how cleaners earn a reputation for breakage. The preview shows you exactly how many there are and what they weigh. If they bother you, the EMERGENCY lever takes them, and Chrome's *Continue running background apps* setting turns off the spigot.

**It closed something I needed.**
`decisions.log` has the name, size, and method of every close. Everything is one double-click from coming back — and whatever it was, you can pin it Sacred so it never happens again.

**My RAM creeps back a minute later.**
Services respawn (platform helpers do that). The lever still works on them, and the preview will keep telling you they're back.

**Why is my GPU driver / audio / Defender never touched?**
That's the Sacred tier: the system list ships preclassified, and it errs heavily toward "leave it alone."

## Status

In daily production use right now. Next up: a run-at-startup opt-in and a tray icon, so the card is there before you need it.

## License

MIT — do whatever you want with it. Feedback and pull requests welcome; issues open on GitHub.

*Made by a person, on a machine that was getting slow.*
