# Goghle

Goghle is a minimal, local-first desktop photo browser — a spiritual successor
to the classic Picasa idea: browse folders where they live, stay out of the
way, and let the photographs dominate. Built in Rust with Iced. The design
language is SpaceX-inspired: near-black surfaces, white type, thin borders, no
visual noise.

## Build and run

Rust 1.95 or newer is required.

```sh
cargo run --release
```

On first launch, choose **Add Folders** and select one or more folders containing
photos (use multi-select in the system dialog).
For development verification:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo bench
```

## Supported formats

- JPEG
- PNG
- WebP
- GIF (first frame)
- TIFF

HEIC/HEIF and AVIF are not supported in the MVP: neither decoder is bundled
(AVIF decoding would require the system `dav1d` library), so both are excluded
rather than being indexed as files that cannot be displayed. A file with a
supported extension but
invalid contents stays visible in the catalog with unknown dimensions; opening
it fails safely without stopping the scanner.

EXIF orientation is applied during display. Dimensions, orientation, and
capture date are indexed when available. Capture dates without a timezone are
interpreted as UTC for deterministic ordering.

## Privacy and originals

Goghle uses a referenced-folder library. It does not import, move, edit, or
delete original photos. Removing a folder from Goghle removes only its
catalog records and generated thumbnails. The local catalog, settings, and
thumbnail cache live in the operating system's standard per-user Goghle
application directories. On first launch after a rename, existing Amberglass
or Viewer directories are moved when possible or copied without overwriting
newer files, so settings, the catalog, and cached thumbnails remain available.
There is no cloud sync, telemetry, face recognition, or network upload.

## Keyboard shortcuts

Press `?` in the app for an on-screen cheat sheet.

Library:

- Tab / Shift+Tab: cycle the major toolbar and gallery targets
- Arrow keys: move the keyboard focus through the gallery
- Space: add or remove the focused photo from the tray
- `/` or `Cmd/Ctrl+F`: focus search
- `S`: star the hovered photo
- `X`: hide / reject the hovered photo
- `T`: add or remove the hovered photo from the tray
- `Enter`: open the hovered photo
- `?`: toggle shortcut help

Viewer:

- Arrow Right, Arrow Down, or Space: next photo
- Arrow Left or Arrow Up: previous photo
- Home / End: first / last photo
- `+` / `-`: zoom in / out
- `0`: fit to window
- `1`: actual size
- `E`: edit mode
- `I`: toggle photo details
- `S`: star
- `X`: hide / reject
- `T`: tray
- `A`: add to target album
- `F`: toggle full screen
- `R`: reveal the original in the platform file manager
- Escape: leave edit / full screen, then return to the library
- `?`: toggle shortcut help

The mouse wheel zooms, dragging pans a zoomed photo, and double-click toggles
fit/actual size. Viewer chrome fades after a few seconds of inactivity.

## macOS packaging

Install cargo-packager and create unsigned `.app` and `.dmg` artifacts:

```sh
cargo install cargo-packager --locked
rm -rf dist
cargo packager --release
```

The packaging metadata in `Cargo.toml` fixes the product name, bundle
identifier, formats, output directory, and release build command. Clearing
`dist` first avoids mixing artifacts from previous runs. The resulting bundle
is intentionally unsigned; distribution outside local testing requires an
Apple Developer ID, signing, notarization, and stapling performed by the
release environment. No signing secrets are needed for local packaging.

## MVP limitations

- No HEIC/HEIF, AVIF, RAW, video, animated GIF playback, editing, managed
  imports, or cloud features.
- Folder watching depends on filesystem notifications; unavailable drives and
  permission errors are reported and retried on a later reconciliation.
- Thumbnail cache cleanup is demand-driven and memory is bounded; the disk
  cache is not currently governed by a global size limit.
- Native screen-reader semantics are limited by Iced 0.14; keyboard focus,
  visible focus rings, shortcuts, and contextual control labels are provided.
