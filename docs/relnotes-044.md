## v0.4.4 — the whole hypervisor family is Sacred

Mike pinned `vmware.exe` and `tpm2emu.exe`, ran EMERGENCY, and his work VM died anyway: VMware Workstation runs a guest as a *family* of processes, and the sweep found one he couldn't be expected to know about — `mksSandbox.exe`, the display/device-emulation worker.

Fix isn't more name-whack-a-mole:

- **Anything installed under `C:\Program Files\VMware\` (or VirtualBox) is Sacred, whatever it's called** — current helpers and ones VMware invents in an update.
- Hyper-V's `vmmem`/`vmwp` protected by name (they expose no useful path).
- 2 new classifier unit tests, including one that literally re-runs the incident.
- Tray right-click + real left-click fix from this morning rides along.

Asset: `memory-saver.exe` — release build, no installer.