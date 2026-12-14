# Snapr

Screenshots, screen recording, annotation and OCR for **macOS 13+** and **Windows 10/11**,
in the spirit of CleanShot X. Written in Rust with the [Rune](https://github.com/anomalyco/rune)
UI framework. MIT licensed.

> **Status: early.** Everything below is implemented, but the app has so far only been built
> and unit-tested; the macOS and Windows builds still need hands-on testing on real machines.
> See [Known gaps](#known-gaps).

## Features

| | |
|---|---|
| **Capture** | Area (with magnifier, crosshair, size readout, arrow-key nudging), window (with optional shadow), fullscreen, previous area, all-in-one mode with a toolbar, self-timer, multi-monitor and HiDPI |
| **Quick Access** | A stack of fresh captures in a screen corner: copy, save, annotate, pin, drag into any app, auto-close |
| **Editor** | Arrow (three styles), line, rectangle, ellipse, pen, highlighter, text (plain, outlined, filled), numbered counters, blur, pixelate, spotlight, crop, undo/redo, background tool (gradients, padding, rounded corners, shadow), copy, save, save as, drag out, pin |
| **Pin to screen** | Float a capture above every window; zoom, fade, copy, drag |
| **Recording** | Screen area to MP4 (H.264) or GIF, pause/resume, countdown, show/hide pointer, frame rate settings |
| **Scrolling capture** | Scroll the page yourself; frames are stitched as you go |
| **Text recognition (OCR)** | Select an area and its text goes to the clipboard (Apple Vision on macOS, Windows.Media.Ocr on Windows) |
| **History** | Every capture and recording, with thumbnails; open, copy, pin, reveal, delete, auto-prune |
| **Other** | Hide desktop icons, global shortcuts with a recorder, menu-bar / tray menu, launch at login, light and dark themes, PNG/JPEG/WebP, file name templates |

## Default shortcuts

| Action | macOS | Windows |
|---|---|---|
| Capture fullscreen | ⌥⇧1 | Alt+Shift+1 |
| Capture area | ⌥⇧2 | Alt+Shift+2 |
| Capture window | ⌥⇧3 | Alt+Shift+3 |
| Capture previous area | ⌥⇧4 | Alt+Shift+4 |
| Record video (MP4) | ⌥⇧5 | Alt+Shift+5 |
| Record GIF | ⌥⇧6 | Alt+Shift+6 |
| Capture text (OCR) | ⌥⇧7 | Alt+Shift+7 |
| Scrolling capture | ⌥⇧8 | Alt+Shift+8 |
| Self-timer | ⌥⇧9 | Alt+Shift+9 |
| All-in-one | ⌥⇧0 | Alt+Shift+0 |
| Open history | ⌥⇧H | Alt+Shift+H |
| Pin last capture | ⌥⇧P | Alt+Shift+P |

Change them in **Settings → Shortcuts**. On macOS, ⇧⌘3/⇧⌘4 stay with the system screenshot tool
unless you turn those off in System Settings and pick them here.

## Building

```sh
# Rust comes from rust-toolchain.toml
cargo build --release -p snapr
./target/release/snapr
```

- **macOS**: the first capture asks for Screen Recording permission (System Settings → Privacy
  & Security). Restart Snapr after granting it.
- **Windows**: builds with the MSVC toolchain.
- **Linux** builds and runs the tests and previews with a synthetic screen; it isn't a target.

Try single screens with sample data, without any permissions:

```sh
cargo run -p snapr -- --preview editor       # also: editor-background, settings, history, picker, quick
cargo run -p snapr -- --preview editor --snap editor.png   # headless snapshot
```

## Releasing

1. Set the version in the root `Cargo.toml` and write `docs/releases/vX.Y.Z.md`.
2. Merge to `main`, then push a tag: `git tag vX.Y.Z && git push origin vX.Y.Z`.
3. The Release workflow builds `Snapr-X.Y.Z-macos-arm64.zip`, `-macos-x64.zip` and
   `-windows-x64.zip` and opens a **draft** release with them. Check it, then publish it on GitHub.

The macOS app is ad-hoc signed only, and the Windows build is unsigned.

## Layout

```
app/                 the Snapr app (Rune UI)
  src/app.rs         background app: settings, history, shortcuts, capture → clipboard/disk/Quick Access
  src/picker.rs      full-screen area/window picker with magnifier and toolbar
  src/quick.rs       Quick Access overlay and toasts
  src/editor.rs      annotation editor window
  src/pin.rs         pinned captures
  src/record.rs      recording HUD, countdown, self-timer
  src/scroll.rs      scrolling capture HUD
  src/history_win.rs history window
  src/settings_win.rs settings window
  src/tray.rs        menu-bar / tray menu
  src/preview.rs     --preview screens with sample data
crates/
  snapr-core         settings, actions and default shortcuts, geometry, file naming
  snapr-capture      screen and window capture (xcap on macOS/Windows, synthetic elsewhere)
  snapr-annotate     the annotation document and its CPU renderer
  snapr-scroll       stitching for scrolling capture
  snapr-record       MP4 (openh264) and GIF recording
  snapr-ocr          Apple Vision / Windows.Media.Ocr
  snapr-history      capture history on disk
  snapr-platform     desktop icons, capture sound
docs/RUNE.md         how Rune is pinned and how to move to a newer commit
```

## Known gaps

- Only compiled and unit-tested so far; needs real testing on macOS and Windows.
- Recordings have no audio.
- MP4 uses Cisco's openh264 encoder built from source. H.264 is patent-encumbered; distributing
  binaries may need Cisco's prebuilt binary or the OS encoders (AVFoundation / Media Foundation)
  instead.
- A selection can't span two displays.
- Not code-signed or notarized; no auto-update.
- macOS hides desktop icons by restarting Finder.

## Tiếng Việt

Snapr là app chụp và quay màn hình cho macOS 13+ và Windows 10/11, theo phong cách CleanShot X,
viết bằng Rust và Rune, giấy phép MIT. Kế hoạch ban đầu nằm trong [PLAN.md](PLAN.md). Hiện app
mới được biên dịch và chạy unit test, chưa được thử trực tiếp trên máy Mac và Windows thật.

## License

MIT, see [LICENSE](LICENSE). The bundled Inter typeface is under the SIL Open Font License
(`assets/fonts/Inter-LICENSE.txt`).
