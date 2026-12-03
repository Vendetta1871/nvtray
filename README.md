# nvtray

NVIDIA GPU activity tray icon for Linux — like the classic Windows
"GPU Activity" notification icon: a gray chip in the system tray that
lights up with a rainbow gradient while the GPU is under load.

![icon states](.github/icon-states.png)

Idle and active, on a dark and on a light panel.

## Features

- Sits in the system tray via the StatusNotifierItem protocol
  (works natively on KDE Plasma / Wayland, GNOME with an SNI extension, etc.)
- Polls GPU utilization once per second through NVML
  (`libnvidia-ml.so`, no `nvidia-smi` spawning) — 0% CPU when idle
- Icon appears only while an NVIDIA GPU is present in the system;
  unplug the eGPU / unload the driver and the icon disappears,
  plug it back and it returns automatically
- Follows the system light/dark theme: a dark chip with a light frame on a
  dark panel, a light chip with a dark frame on a light one, switching live
  when you change the KDE color scheme
- Tooltip shows GPU and memory-controller utilization
- Left-clicking the icon opens `nvidia-settings` (when installed);
  the right-click menu has "Open Settings", "Safely Remove" and "Quit"
- "Safely Remove" prepares an eGPU for hot unplug, like ejecting a USB drive
- Single small static-ish binary (~3 MB)

## Build

```sh
cargo build --release
```

The binary is `target/release/nvtray`. Just run it — no arguments,
no configuration. Right-click the icon for a Quit entry.

## Safely Remove

Pulling a Thunderbolt eGPU while the NVIDIA driver still uses it can freeze
the system, so "Safely Remove" in the right-click menu does the preparation
first. nvtray closes its own NVML session and runs the
`/usr/lib/nvtray/nvtray-eject` helper through `pkexec`. The helper:

1. refuses if any process still holds an NVIDIA device node open (CUDA/NVML
   programs, `nvtop`/`btop`, a compositor or Xwayland on the GPU's DRM node)
   or a buffer exported by the GPU (frames of a game that ran on it, kept by
   the compositor, Steam game recording or a screen-capture client), and
   lists those programs in a notification;
2. stops `nvidia-persistenced` if it is running;
3. unloads the NVIDIA kernel modules, which fails while anything inside the
   kernel still uses them, so it is a final idle check (retried for a few
   seconds while a program that has just exited releases its buffers);
4. removes the GPU (all of its PCI functions) from the PCI bus.

A "can be unplugged" notification then appears and the icon goes away. The
modules load again on their own when the GPU is plugged back in. The polkit
policy `io.github.vendetta1871.nvtray.eject` lets the active local user run
the helper without a password; edit it (or add a polkit rule) to require
one. To bring an ejected but still connected GPU back without replugging,
run `echo 1 | sudo tee /sys/bus/pci/rescan`.

## Theme

The icon variant is picked from the desktop's color-scheme preference
(the `org.freedesktop.appearance` XDG portal setting, which KDE keeps in
sync with the active color scheme); without a portal it falls back to
reading KDE's `kdeglobals`. Set `NVTRAY_THEME=light` or `NVTRAY_THEME=dark`
to pin one variant instead.

## Autostart

KDE Plasma: System Settings → Autostart, or drop a desktop file into
`~/.config/autostart/`. The AUR package installs
`/usr/share/applications/nvtray.desktop` that can be enabled there.

## Dependencies

- Runtime: NVIDIA proprietary driver (`libnvidia-ml.so.1`, `nvidia-utils` on Arch)
- "Safely Remove": `polkit` (`pkexec`), `psmisc` (`fuser`), `kmod`
- Build: Rust toolchain (`cargo`)

## License

GNU General Public License v3.0 or later — see [LICENSE](LICENSE).
