# Changelog

## Unreleased

## v0.6.1

### New
- **Settings** panel, opened with Ctrl+, or from the ⋯ menu: the theme, next photo after rating and the preview cache in one place
- **Next photo after rating**: turn it on in Settings, and rating or labelling one photo moves on to the next
- **Preview cache**: choose how much room the previews Index keeps may take, from 2 to 20 GB, or empty it
- **Stop** button for converting to DNG, exporting and My Style; what's done stays, and closing Index during one of these asks first
- **Get photos** remembers what it copied: put the same card in again, and only the new photos are ticked

### Changed
- **Undo** with Ctrl+Z also takes back renames, moves and stacks, and after a delete, copy or conversion tells you where to look; it reaches back to when you started Index, and History has everything older, now with its folder
- **Loupe** shows the photo's stars and label, and rating, labelling and Delete there change only the photo you see
- **Export** always has a photo's current look, also after My Style, a paste or a reset, without opening it in Camera Raw first
- **Messages** that need reading stay until you close them, list every photo that failed, and show in front of an open dialog
- **Filters**: an empty grid and the status bar say when photos are hidden, with Clear filters right there
- **Right-click menu**: videos, PDFs and other files no longer get Camera Raw actions, and Export counts only photos
- **Online-only photos**: rating or labelling a DNG, JPEG or TIFF that's still in the cloud asks you to download it first
- **My Style** no longer leaves backup files next to your photos: Ctrl+Z puts back what Apply replaced

### Fixes
- **Rating and deleting** keep your place: when a photo leaves the grid, the next one is selected
- **Keyboard**: the arrow keys, ratings and Ctrl+Z work wherever you clicked last, and in the loupe Ctrl+Z undoes instead of zooming
- **Undo** no longer gets stuck on a photo that's gone, and right after a big rating it undoes that one, not the change before it
- **Get photos**: Stop also works while converting to DNG, and trying again after a failure no longer copies the rest twice
- **Folders**: the tree stays up to date, favorites and tabs follow a folder you rename or move, tabs on a drive that's off stay open, and a folder that doesn't open says why
- **Downloads**: with "all" on, photos hidden by a filter and photos that arrive later download too
- **Safer writes**: a sidecar or JPEG whose metadata can't be read in full is no longer written over, and a power cut no longer costs you a photo Index was writing into
- **Ratings and labels** of videos, PSDs and other files no longer mix with those of a raw photo of the same name
- **Batch rename and Auto-stack** act on the folder they were opened on, and renaming keeps photos with accented names in their stack
- **My Style**, Convert and Export no longer stay "already running" after an error

### Other
- **Smaller fixes**: right colours in thumbnails of Display P3 and Adobe RGB photos, tooltips in front of dialogs, Copy Camera Raw settings from the photo you right-clicked, and F5 or a dropped file no longer reloads the app

## v0.5.0

### New
- **Labels and ratings for every file**: videos, PNGs, PSDs, PDFs and any other file can now be rated and labelled; Index keeps these in a hidden file in the folder, which follows them when you rename, move or copy them in Index

## v0.4.2

### Fixes
- **Preview**: portrait photos no longer show too low for a moment when you select them

## v0.4.1

### Fixes
- **Preview**: some JPEGs, such as Photoshop exports, no longer show sideways while their thumbnail is upright, and no longer grow as the sharp version loads

## v0.4.0

### New
- **Tabs**: keep several folders open in tabs at the top of the window, each with its own selection, search, filters and back and forward. Ctrl+T opens one, Ctrl+W closes it, Ctrl+Tab switches, and dragging a tab moves it along the row; middle-click a folder or choose Open in new tab. Index reopens your tabs when it starts
- **Claude** can work in Index: browse folders, look at photos, rate and label them, read, paste and set Camera Raw settings, stack, apply My Style, export, convert to DNG and send photos to Image Processor. What it does shows in the grid at once, and Ctrl+Z undoes its changes to photos. Diagnostics shows how to add Index to Claude
- **Redo** with Ctrl+Y or Ctrl+Shift+Z: does again what the last undo took back, one step at a time

### Changed
- **Right-click menus**: tabs get Duplicate, Close other tabs and Close tabs to the right, the folders in the path bar get a menu, photos get Export and Convert to DNG, and Redo sits under Undo

### Fixes
- **Grid**: in some folders the photos no longer jump back and forth between two layouts
- **Text** in the panels and tabs no longer gets selected when you drag across it

## v0.3.1

### New
- **Diagnostics** in the ⋯ menu lists the versions of Index, Windows and Camera Raw and the folders Index keeps its data in; Copy puts it on the clipboard for a bug report

## v0.3.0

### New
- **Undo** what Index wrote into photos with Ctrl+Z: ratings, labels, pasted settings and My Style. The History button lists each change to undo, including what you did in Camera Raw after opening photos from Index
- **Reset settings to default** in the right-click menu puts photos back as Camera Raw first opens them, crop included
- **AI edits to update:** a filter lists the photos whose AI masks or Denoise Camera Raw must compute again, after pasting AI masks or converting to DNG; open them all in Camera Raw from the right-click menu
- **Camera Raw's GPU:** when Photoshop was closed while Camera Raw started, Camera Raw quietly runs without the GPU from then on; Index says so and turns it back on with one click

## v0.2.0

### New
- **Browse** your photo folders the way Bridge does: DNG, raw (NEF), JPEG and video, with previews read from the photos themselves, so folders on a NAS or in QSync open quickly
- **Ratings and labels** go straight into the photos, where Camera Raw and Bridge read them; filter a folder by rating, label, file type and more
- **Stacks** group photos such as brackets and HDR sets, and travel with the folder when it syncs
- **Get photos** from a memory card into folders by date, with new names, and turn them into DNGs on the way
- **Convert to DNG** with Adobe DNG Converter, in three sizes, the smallest about a third of the raw file
- **Copy and paste Camera Raw settings** one setting at a time, masks by name, with presets
- **My Style** learns how you edit and edits unedited photos the same way
- **Export** JPEG, PNG, WebP or AVIF at a size, in sRGB, Display P3 or the photo's own color profile
- **Videos** play in Preview and in the loupe
- **Updates:** Index looks for a new version when it starts, and installs it when you say so
