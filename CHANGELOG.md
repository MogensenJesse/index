# Changelog

## Unreleased

### New
- **Claude** can work in Index: browse folders, look at photos, rate and label them, read, paste and set Camera Raw settings, stack, apply My Style, export, convert to DNG and send photos to Image Processor. What it does shows in the grid at once, and Ctrl+Z undoes its changes to photos. Diagnostics shows how to add Index to Claude
- **Redo** with Ctrl+Y or Ctrl+Shift+Z: does again what the last undo took back, one step at a time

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
