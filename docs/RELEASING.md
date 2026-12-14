# Building and releasing Snapr

## Build from source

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

The README screenshots in `docs/screenshots/` come from these `--snap` previews.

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

## Known technical gaps

- Only compiled and unit-tested so far; needs real testing on macOS and Windows.
- MP4 uses Cisco's openh264 encoder built from source. H.264 is patent-encumbered; distributing
  binaries may need Cisco's prebuilt binary or the OS encoders (AVFoundation / Media Foundation)
  instead.
- macOS hides desktop icons by restarting Finder.
