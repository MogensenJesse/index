# Index

A Windows photo browser for Camera Raw photos. It reads everything from the photos themselves: the previews Camera
Raw renders into DNGs, the camera's own JPEG inside raw files (NEF), EXIF, and ratings and labels from XMP. No Adobe
Bridge needed.

## Run and build

```powershell
pnpm install
pnpm tauri dev      # development, hot reload
pnpm tauri build    # NSIS installer in <target>\release\bundle\nsis\
cargo test --manifest-path src-tauri\Cargo.toml   # some tests use photos in QSync and skip when they're absent
```

If the project sits in a deeply nested folder, the Rust build can hit Windows' 260-character path limit (`LNK1104`).
Point the build output somewhere short first: `$env:CARGO_TARGET_DIR = 'C:\build\index'`.

## How it works

- `src-tauri/src/fs.rs`: drives, folders and photos on disk, with what each photo says about itself (cached in
  memory per file). Never opens an online-only file (QSync/OneDrive placeholder): one read would download it first.
  Sidecars (`.xmp` settings, `.acr` Camera Raw AI data) are never listed.
- `src-tauri/src/dng.rs`: the TIFF reader for DNG and raw files: previews (JPEG, JPEG XL tiles, Nikon's camera JPEGs)
  and EXIF, also EXIF inside JPEG files.
- `src-tauri/src/preview.rs`: the `bv` image protocol. Grid thumbnails of raw and JPEG files are made once and kept
  in the app's cache folder.
- `src-tauri/src/convert.rs`: raw to DNG with Adobe DNG Converter; the original, its `.xmp` and `.acr` move to
  `Originals\`.
- `src-tauri/src/xmp.rs`: ratings, labels and Camera Raw settings written straight into XMP: the `.xmp` sidecar for raw
  files, inside DNG/TIFF (new packet appended, tag repointed) and JPEG (temp file, renamed over). Previews only show
  new settings once Camera Raw saves the photo.
- `src-tauri/src/rename.rs`: batch rename by name stem (sidecars and RAW+JPEG pairs move together), two-phase.
- `src-tauri/src/stacks.rs`: stacks per folder in a hidden `.index-stacks.json`, so QSync carries them along.
- `src-tauri/src/download.rs`: downloads online-only photos (all in the folder, or the selected ones), three at a time
  in grid order, by reading them through.
- `src-tauri/src/style.rs`: runs Apply My Style (`Documents\Tools\ApplyMyStyle\style.py`) on the chosen raw files.
- `src-tauri/src/lib.rs`: commands and a 1-second poller that reloads the folder when its files change.
- `src/`: React UI. Panels are dockview panels; the layout is saved in localStorage.
