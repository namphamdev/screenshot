# Rune in Snapr

Snapr's UI is written with [Rune](https://github.com/anomalyco/rune), a GPU UI framework in
Rust. Rune is pre-release and changes quickly, so Snapr pins **one commit** of it.

## Where the pin lives

Every Rune line in the root `Cargo.toml` names the same `rev`:

- `rune` and `rune-kit` under `[workspace.dependencies]`
- `winit`, `sctk-adwaita`, `parley_engine`, `wgpu-hal` and `naga` under `[patch.crates-io]`
  (Rune ships patched forks of these; they must come from the same commit)

`rust-toolchain.toml` pins the Rust version Rune's commit builds with.

## Moving to a newer Rune

1. Pick a commit on Rune's `dev` branch whose CI is green.
2. Replace the `rev` in all seven lines, and update `rust-toolchain.toml` if Rune's own
   `rust-toolchain.toml` changed.
3. `cargo update -p rune` then `cargo build --workspace && cargo test --workspace`.
4. Run the previews (`cargo run -p snapr -- --preview editor`, and the others listed in
   `app/src/preview.rs`) and check every screen still looks right.
5. Try the real flows on a Mac and a Windows PC: area, window and fullscreen capture, Quick
   Access, the editor, pin, recording, scrolling capture, OCR, shortcuts and the tray menu.

## Rune APIs Snapr leans on

- `App::windowless().keep_running().accessory()`: the menu-bar app with no main window
- Overlays (`OverlaySpec`, `OverlayPlacement::FullScreen`, `OverlayLevel::AboveStatus`,
  `exclude_from_capture`): the area picker, Quick Access, HUDs, pins and toasts
- `open_window` with `WindowSpec`: the editor, history and settings windows
- `AppHandle::register_shortcut`: global shortcuts
- `Tray`: the menu-bar / system-tray menu
- `clipboard_write_formats`, `Tx::save_file`, `open_path`, `reveal_path`, `set_login_item`
- `rune_kit::ShortcutRecorder` in Settings
