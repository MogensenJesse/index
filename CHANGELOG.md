# Changelog

## Unreleased

### New
- **Stop** button for converting to DNG, exporting and My Style: it stops after the photos being worked on, and what's done stays
- **Get photos** remembers what it copied: put the same card in again, and only the new photos are ticked
- **Settings** panel, opened with Ctrl+, or from the ⋯ menu, at the right of the window: the theme, the options below and the preview cache in one place
- **Next photo after rating**: turn it on in Settings, and rating or labelling one photo moves on to the next; with several selected, the selection stays
- **Preview cache**: choose how much room the previews Index keeps may take, from 2 to 20 GB (5 by default), and see how much they take now; past the limit, the ones you looked at longest ago are deleted, and Empty cache deletes them all

### Changed
- **Messages** that need reading (errors, instructions, ones with a button) stay until you close them, list every photo that failed and why, and show inside the open dialog instead of behind it
- **Filters**: an empty grid and the status bar say when photos are hidden, with Clear filters right there
- **Right-click menu**: videos, PDFs and other files no longer get Camera Raw actions, and Export counts only the photos it can export
- **Undo** with Ctrl+Z also takes back renames, batch renames, moves and stacks, and Ctrl+Y does them again; after a delete, copy, new folder or conversion it tells you where to look instead of undoing an older rating
- **Undo** reaches back to when you started Index; History has everything before that, and now shows which folder each change was in
- **Export** always has a photo's current look: DNGs edited by My Style, a paste, a reset or Claude no longer need opening in Camera Raw first, and an undo counts too
- **My Style** no longer leaves backup files next to your photos: History already keeps what Apply replaced, and Ctrl+Z puts it back
- **Loupe** shows the photo's stars and label, and rating, labelling and Delete there change only the photo you see, even with several selected or a stack collapsed
- **Online-only photos**: rating or labelling a DNG, JPEG or TIFF that's still in the cloud asks you to download it first, instead of downloading it while every other change waits

### Fixes
- **Folder tree** shows folders you made, renamed or moved right away, and lists a branch again each time you open it, so a drive that was asleep no longer stays empty
- **Favorites, tabs and back** follow a folder you rename or move in Index
- **Tabs** on a drive or NAS that's off when Index starts stay open instead of disappearing
- **Folders that don't open** say why in plain words, with Try again and Unpin from Favorites, and a typed path is recognised whatever its capitals
- **Renaming**: F5 no longer reloads the app and right-click shows the text menu; a file dropped on Index from Explorer no longer replaces the app
- **Downloads**: with "all" on, photos hidden by a filter and photos that arrive later download too; the button now says what's on ("Downloads: all"), and online-only photos are called that whichever service they're in
- **Copy Camera Raw settings** in the right-click menu copies from the photo you right-clicked, not the one you clicked last
- **Tooltips** show in front of dialogs and menus
- **Opening** hundreds of photos at once says that's too many, instead of that Photoshop wasn't found
- **Get photos**: Stop also works while converting to DNG, and when some photos fail, only those stay ticked, so trying again no longer copies the rest twice
- **Closing Index** while it copies, converts, exports or edits photos asks first, then finishes the photos it's on instead of leaving them half done
- **Undo** no longer gets stuck on a photo you deleted or renamed since, and Ctrl+Z right after a big rating undoes that one, not the change before it
- **Delete** says what was really deleted when you cancel halfway, and no longer mentions the Recycle Bin for network drives, which have none
- **Rating and deleting**: when the photo you rate, delete or stack leaves the grid, the next one is selected, instead of the arrow keys starting over at the top of the folder, or the loupe disappearing
- **Keyboard**: the arrow keys move in the grid wherever you clicked last, ratings and Ctrl+Z also work right after you moved a slider or ticked a box, and Shift+click no longer selects from the top when its first photo is gone
- **Batch rename and Auto-stack** act on the folder they were opened on, even when you press back or forward while they're open
- **Safer writes**: a sidecar or JPEG whose metadata can't be read in full is no longer written over, and a photo is no longer lost when the power goes out while Index writes into it
- **Ratings and labels** of videos, PSDs and other files no longer show those of a raw photo with the same name, rating one no longer makes Index read the others again, and a deleted file's rating no longer passes to a new file with its name
- **My Style** no longer stays "already running" after an error, nor fails on some mixes of shoots; Convert and Export recover the same way
- **Loupe**: Esc in a zoomed photo goes back to fit, and a second Esc closes the loupe; Ctrl+Z undoes instead of zooming
- **Paste settings** shows the masks of the photo you copied from last, not the one before
- **Stacks**: arrow keys select a collapsed stack's photos, as a click does; renaming keeps photos with accented names in their stack
- **Grid and panels**: JPEG thumbnails in wide colour spaces (Display P3, Adobe RGB) keep their colours, Metadata, Filter, My Style and Favorites get their scrollbar, and tooltips no longer show old text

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
