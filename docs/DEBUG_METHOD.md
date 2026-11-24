# Visual parity debugging method

This is the workflow used for the Mages rewrite. Keep it for every agent so
parity fixes are based on side-by-side evidence, not guesses.

## Two windows, two stacks

- The Compose MP reference is a JVM/X11 window. Put it on an isolated
  Xwayland display so XTest clicks work:
  `Xwayland :73 -auth <xauth> -geometry 1280x900 -noreset`, then launch
  `desktopApp/build/compose/binaries/main/app/Mages/bin/Mages` with
  `DISPLAY=:73`, `XAUTHORITY=<xauth>` and `WAYLAND_DISPLAY` unset.
- The Repose rewrite is a native Wayland window. `xdotool` clicks do **not**
  reach it. Only the user should click through its screens and report overlaps.

## Find and focus the native window

The Mages window UUID changes on every restart. Get it with:

```sh
DISPLAY=:0 xdotool mousemove 600 400
gdbus call --session --dest org.kde.KWin --object-path /KWin \
  --method org.kde.KWin.queryWindowInfo
```

Activate the native window through KWin:

```sh
gdbus call --session --dest org.kde.KWin \
  --object-path /org/kde/KWin/Effect/WindowView1 \
  --method org.kde.KWin.Effect.WindowView1.activate "['<UUID>']"
```

## Capture

Use `spectacle` in active-window mode. Full-screen capture comes out black:

```sh
DISPLAY=:0 WAYLAND_DISPLAY=wayland-1 spectacle -b -a -o <path>
```

## Input injection does not work here

An earlier attempt built a `uinput` injector under `/tmp/opencode/`. It has
ACL access (`/dev/uinput` user `ymsr:rw-`) and the device registers, but KWin
does not apply its relative pointer events — the pointer stays at
`x:1416 y:583`. Keyboard shortcuts such as Ctrl+Shift+I (inspector) also
cannot be injected. Do not spend time on this again; ask the user to click the
screen and describe the overlap.

## Fix rule

Compare against the Kotlin source and
`~/temp/compose-multiplatform-core` (Material 3 / Scaffold contract). Fix the
app first. Change Repose only when its behavior demonstrably differs from
Compose MP. Record the state in `docs/PARITY.md`; never add a placeholder
screen or a hack.
