# Index

A Windows photo browser for Camera Raw photos. It reads everything from the photos themselves: the previews Camera
Raw renders into DNGs, the camera's own JPEG inside raw files (NEF), EXIF, and ratings and labels from XMP. No Adobe
Bridge needed.

## Run and build

From `D:\index`:

```powershell
pnpm install
pnpm tauri dev      # development, hot reload
pnpm test           # UI logic: sorting, filters, stacks, rename and import rules, selection, grid maths, settings
pnpm tauri build    # NSIS installer in src-tauri\target\release\bundle\nsis\
cargo test --manifest-path src-tauri\Cargo.toml
```

Rust tests that need real photos, DNG Converter or the image model are `#[ignore]`d with the reason; on a PC that
has them, run one by name: `cargo test --manifest-path src-tauri\Cargo.toml -- --ignored raw_camera_jpegs`. The
photos' paths come from the `INDEX_TEST_*` variables its reason names, kept in `src-tauri\.cargo\config.toml` under
`[env]` (git ignores that file); a test whose photos aren't set skips. The
benchmarks are ignored tests too; each says how to run it.

Export runs on libvips through the `vips-pipeline` crate, shared with Image Optimizer: the build expects that
repository at `D:\image-optimizer` (next to this one, on a branch that has `crates\vips-pipeline`), with libvips
extracted to its `vendor\libvips-native` (see the crate's `build.rs`), or `VIPS_DIR` pointing at a libvips folder.
`build.rs` copies the libvips DLLs into `src-tauri\native-dlls\` for the installer, whose hook
(`windows\hooks.nsh`) puts them next to `index.exe`; debug builds get them next to the exe directly.

Releases are built on GitHub from a version tag (`.github/workflows/release.yml`), and installed copies update
themselves from them: `CLAUDE.md`, Releases, says how to make one.

If the project sits in a deeply nested folder, the Rust build can hit Windows' 260-character path limit (`LNK1104`).
Point the build output somewhere short first: `$env:CARGO_TARGET_DIR = 'C:\build\index'`.

## How it works

The Rust side (`src-tauri/src/`) reads and writes the photos; the React side (`src/`) shows them.

- `fs.rs`: drives, folders, the file-type table, safe writes (temp file flushed, then renamed over), the hidden JSON
  files Index keeps in a folder, and the open tabs. `listing.rs`: a folder's files with what each photo says about
  itself (cached per file, and per folder in the app's cache folder, so a folder opened before lists without reading
  its photos again; a new folder lists at once and its photos follow as they're read, in name order). Neither ever
  opens an online-only file (QSync/OneDrive placeholder): one read would download it first. Sidecars (`.xmp`, `.acr`,
  `.xmp.bak`) are never listed.
- `tiff.rs`: the TIFF reader for DNG and raw files: previews (JPEG, JPEG XL tiles, Nikon's camera JPEGs) and EXIF,
  also EXIF inside JPEG files. `jpeg.rs`: JPEG segments, size, scaling and encoding. `dates.rs`: EXIF/XMP dates.
- `video.rs`: `.mp4`/`.mov` length, frame rate, size, camera and capture date from the `moov` box (a Nikon's own tags
  and a phone's keys give local time; otherwise UTC turned local), and its first frame, decoded upright by Windows'
  Media Foundation (Explorer's own thumbnail is a frame some seconds in).
- `preview.rs`: the `preview` image protocol (`thumb`, `medium`, `large`, `full`, and `video`, a video in ranges
  for the player). Grid thumbnails and the 2,048 px
  pictures Preview and the loupe show are made once and kept in the app's cache folder; `full` is only for zooming.
  Requests are served newest first, four at a time for a network share, so after a scroll the tiles in view
  load first.
- `xmp.rs`: ratings, labels and Camera Raw settings written straight into XMP: the `.xmp` sidecar for raw files,
  inside DNG/TIFF (new packet appended, tag repointed) and JPEG. Previews only show new settings once Camera Raw saves
  the photo. Copy/paste settings goes by Camera Raw's own settings, in its panel groups, and masks one by
  one by name (they join the target's own); what belongs to one photo (crop, spot removal, masks, lens blur, geometry,
  AI Denoise) only pastes when ticked; the data tables a setting points to go with it. Presets save a set of ticks.
  A sidecar or JPEG whose XMP can't be read in full is never written over. `labels.rs`: ratings and labels for the
  files that can't hold XMP (videos, PNG, PSD, PDF...), per folder in a hidden `.index-labels.json`.
- `history.rs`: undo and redo for what Index writes into photos (rating, label, paste, reset, My Style), each photo's
  XMP from before kept per operation; a photo changed since is left as it is. Renames, moves and stacks go back too,
  never over another file; a delete, copy, new folder or conversion is only noted, so Ctrl+Z says where to look
  instead of undoing something older. Ctrl+Z reaches back to when Index started, the History dialog further. Photos
  opened in Camera Raw are snapshotted first, so what was done there can be undone too. `camera_raw.rs`: fresh previews of photos whose Camera
  Raw settings Index changed, from a renderer installed apart; without it the photos' own previews show.
  `gpu_watch.rs`: notices when Camera Raw will start without its GPU after being cut off, and turns it back on.
- `mcp.rs`: Index as an MCP server, so Claude can browse, see and edit photos in the open app; what it writes goes
  through History like your own changes.
- `convert.rs`: raw to DNG with Adobe DNG Converter; the original and its sidecars move to `Originals\`. Three
  compressions, picked in the Convert button's ▾ and in Get photos: rounded (`quantize.rs` rounds the raw values to
  steps of one noise sigma, from the DNG's NoiseProfile, then lossless JPEG XL: about a third of the raw file),
  lossless JPEG XL, or classic lossless JPEG for apps without JPEG XL.
  `rename.rs`: batch rename by name stem, two-phase, sidecars along. `stacks.rs`: stacks per folder in a hidden `.index-stacks.json`,
  so QSync carries them along; `filters.rs`: the folder's filters, the same way (`.index-filters.json`). `photoshop.rs`: hands photos to Photoshop's own Image
  Processor over COM, the way Bridge does (`gFilesFromBridge`). `import.rs`: Get photos from a memory card: finds its photos
  (under DCIM), copies each where `src/dialogs/importPlan.ts` planned (never over a file), then DNG; what it copied is kept in
  `imported.txt` in the settings folder, so a card that goes in again starts with only its new photos ticked. `download.rs`:
  online-only photos download three at a time in grid order. `watch.rs`: a poller that reloads the open folder when
  its files change (every second, every few for a folder that takes long to list, like a big one on a network share)
  and notices drives and memory cards coming and going.
  `style.rs`: My Style, which learns your edits and edits unedited DNGs and raw files the same way: the look of the
  best-fitting edit, with each slider and named mask strength predicted per photo and corrected by the photos you
  already edited in the folder (temperature by those in the same light; a photo only brightened to judge it counts as
  unedited, and Apply redoes its own results you haven't touched); its memory is `style.json` in the settings folder.
  In `style/`: `rules.rs`, what counts as an edit, which settings carry over (read from XMP) and the keywords My
  Style marks photos with; `model.rs`, what's predicted per photo and the look it gets; `features.rs`, how a
  photo measured before it was edited (its raw file's camera JPEG, a DNG's original in `Originals`); `predict.rs`,
  the per-slider model (k nearest photos blended with ridge regression, chosen by testing on your own edits);
  `clip.rs`, the image model it matches photos with (open_clip ViT-B/32, LAION-2B), run on the CPU; its weights come
  from the Hugging Face cache or download once (605 MB) into `%LOCALAPPDATA%\com.jessemogensen.index\models`.
  `win.rs`: opening files (photos in Camera Raw via Photoshop; never a program or script) and Explorer. `files.rs`: Explorer's file tools (copy, cut, paste, delete, new folder,
  rename) on the Windows clipboard and through the shell, so Explorer's own dialogs and Recycle Bin apply; a raw
  file's hidden sidecars always go along.
- `export.rs`: the Export panel's job. JPEG (mozjpeg), PNG, WebP or AVIF at a size, in sRGB, Display P3 or the
  photo's own color profile, through libvips (`vips-pipeline`, shared with Image Optimizer), a photo per core at once.
  Pixels come from the file itself (read by libvips), a DNG's Camera Raw preview, or for a raw file, and a DNG
  whose settings changed since that preview, a DNG Converter render in a temp folder (so the edits are in). Every name is picked before writing starts and never overwrites: a
  clash gets " (2)".
- `lib.rs`: the commands (file work on the blocking pool, so a slow share holds up no other command), the long jobs
  (convert, export, My Style, import: one of each at a time, each with Stop; closing the window during one asks
  first) and setup.

In `src/`:

- `api.ts`: the Rust commands and events. `store.ts`: the app's state, the actions that change it and the settings it
  remembers. `connect.ts`: its wiring to the backend's events (places, the tabs from last time, folder changes,
  downloads, memory cards). `mcp.ts`: what Claude's tools see of the app, and showing what they did. `hooks.ts`:
  listening to an event, an element's size.
- `arrange.ts`: what the grid shows (filters, name order, stacks), search and type-to-select matching. `format.ts`: counts, sizes, names, paths and dates.
- `actions.ts`: rate, label, copy/paste settings, stack, open, and the file tools with drag onto a folder.
  `keys.ts`: the app-wide shortcuts. `myStyle.ts`: My Style's runs, shared by its panel and the right-click menu.
  `layout.ts`: the panels' layout, saved in localStorage, and the ⋯ menu's panel list.
- `components/`: the title bar (`Tabs`, a tab per folder, over `Toolbar`, with `PathBar`, `LayoutMenu` and
  `WindowButtons`: the window has no Windows frame), the Convert button, notices, right-click menu, loupe, photo,
  zoom, tooltips (every `title` shows as a kit tooltip), and the shared menu items and progress bar.
- `dialogs/`: paste, auto-stack, rename, History, Diagnostics, updates, and Get photos (`ImportDialog`, its
  `ImportGrid` and `SaveOptions`; the folders and names it plans in `importPlan.ts`).
- `panels/`: the dockview panels (Favorites, Folders, Filter, Content with its `StatusBar`, Preview, Metadata, My
  Style, Export, Settings); the grid's maths in `grid.ts`. `exportSize.ts`: the Export size field ("1x", "0.5x", "1600w", "1200h", "2048px").
- Tests sit next to the code as `*.test.ts`; `testing.ts` builds the file entries tests use.

## UI kit

Every style comes from the kit in `src/ui/`; `src/styles.css` only lays out Index's own panels with it.

- `tokens.css`: the values. Neutral greys with no hue cast (`--bg-0` window, `--bg-1` panels, `--bg-2` controls,
  `--bg-3` menus and dialogs), text in three strengths, one lime `--accent`, status colours with a soft tint each,
  the Bridge label colours, type sizes, spacing (`--space-2` to `--space-24`, named by px), control heights, icon
  sizes, durations, layers, radii. That's the Dark theme; Neutral (mid grey) and
  Light override it (`data-theme` on `<html>`), and so does the grey accent (`data-accent`). Settings picks them.
- `kit.css`: the components (button and status, field and select, search, slider, checkbox, pill, menu, dialog, card
  and tabs (dockview's panels use the same rules), table, list item with place icons and twisty, breadcrumbs, title
  bar (folder tabs, toolbar, window buttons), Settings panel, empty state, status bar, toast, tooltip, progress bar and group, label, note, section head,
  failure list, photo tile, scrollbars). Use these classes before adding CSS.
- `kit/*.html`: one example per component. With `pnpm dev` (or `pnpm tauri dev`) running, open
  <http://localhost:1420/kit.html> to see them all, in each theme; the build leaves the page out.
- Rules: photo selection stays neutral so colours read true; lime only for primary actions, checkboxes, focus,
  the active tab, the slider and the lead photo. Text uses Cal Sans Flex's UI form, titles its Geo form
  (`font-variation-settings: "GEOM" 100`). Corners are squircles (`corner-shape`); pills and dots stay round. Icons
  are Segoe Fluent Icons (`src/icons.tsx`); drives and known folders get one colour each (`--place-*`, `places.ts`).
  Scrollbars come from Graphene (`src/scrollbars.ts`): mark a pane that scrolls up and down with `data-scrollbar`.
  Every right-click shows a kit menu or none (`keys.ts`), never the webview's own.

The font is Cal Sans Flex (SIL Open Font License; see `src-tauri\THIRD-PARTY-NOTICES.txt`), trimmed to the axes
Index uses (optical size, geometric form 25–100, weight 400–700):

```powershell
python -m fontTools.varLib.instancer CalSansFlexVF.ttf ital=0 SHRP=0 YTAS=1440 GE1M=0 GE2M=0 GE3M=0 GEOM=25:100 -o calsans.ttf
python -m fontTools.ttLib.woff2 compress -o src\ui\fonts\CalSansFlex.woff2 calsans.ttf
```
