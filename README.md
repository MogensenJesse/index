# Index

A Windows photo browser for Camera Raw photos. It reads everything from the photos themselves: the previews Camera
Raw renders into DNGs, the camera's own JPEG inside raw files (NEF), EXIF, and ratings and labels from XMP. No Adobe
Bridge needed.

## Run and build

From `D:\index`:

```powershell
pnpm install
pnpm tauri dev      # development, hot reload
pnpm test           # UI logic: sorting, filters, stacks, rename rules, selection, text formats
pnpm tauri build    # NSIS installer in src-tauri\target\release\bundle\nsis\
cargo test --manifest-path src-tauri\Cargo.toml   # some tests use photos in QSync and skip when they're absent
```

If the project sits in a deeply nested folder, the Rust build can hit Windows' 260-character path limit (`LNK1104`).
Point the build output somewhere short first: `$env:CARGO_TARGET_DIR = 'C:\build\index'`.

## How it works

The Rust side (`src-tauri/src/`) reads and writes the photos; the React side (`src/`) shows them.

- `fs.rs`: drives, folders and files on disk, with what each photo says about itself (cached in memory per file), the
  file-type table, safe writes (temp file renamed over) and the last open folder. Never opens an online-only file
  (QSync/OneDrive placeholder): one read would download it first. Sidecars (`.xmp`, `.acr`) are never listed.
- `tiff.rs`: the TIFF reader for DNG and raw files: previews (JPEG, JPEG XL tiles, Nikon's camera JPEGs) and EXIF,
  also EXIF inside JPEG files. `jpeg.rs`: JPEG segments, size, scaling and encoding. `dates.rs`: EXIF/XMP dates.
- `preview.rs`: the `preview` image protocol (`thumb`, `medium`, `full`). Grid thumbnails of raw and JPEG files are
  made once and kept in the app's cache folder.
- `xmp.rs`: ratings, labels and Camera Raw settings written straight into XMP: the `.xmp` sidecar for raw files,
  inside DNG/TIFF (new packet appended, tag repointed) and JPEG. Previews only show new settings once Camera Raw saves
  the photo.
- `convert.rs`: raw to DNG with Adobe DNG Converter; the original, its `.xmp` and `.acr` move to `Originals\`.
  `rename.rs`: batch rename by name stem, two-phase. `stacks.rs`: stacks per folder in a hidden `.index-stacks.json`,
  so QSync carries them along. `download.rs`: online-only photos download three at a time in grid order.
  `style.rs`: runs Apply My Style (`Documents\Tools\ApplyMyStyle\style.py`). `win.rs`: opening files (photos in
  Camera Raw via Photoshop) and Explorer.
- `lib.rs`: the commands, and a 1-second poller that reloads the open folder when its files change.

In `src/`:

- `api.ts`: the Rust commands and events. `store.ts`: the app's state and the actions that change it.
- `arrange.ts`: what the grid shows (filters, sort, stacks). `format.ts`: counts, sizes, names, paths and dates.
- `actions.ts`: rate, label, copy/paste settings, stack, open. `keys.ts`: the app-wide shortcuts. `style.ts`: My Style.
- `components/`: toolbar, status bar, right-click menu, loupe, photo and zoom. `dialogs/`: paste, auto-stack, rename.
- `panels/`: the dockview panels; the layout is saved in localStorage.
- Tests sit next to the code as `*.test.ts`.
