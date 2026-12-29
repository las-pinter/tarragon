<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
  <img src="assets/logo-light.svg" alt="Tarragon" width="320">
</picture>

**Browse thousands of images instantly, without moving a single file.**

A fast, free image browser for artists with too many references, sketches,
and PSD files.

[![Rust](https://github.com/las-pinter/tarragon/actions/workflows/rust.yml/badge.svg?branch=main)](https://github.com/las-pinter/tarragon/actions/workflows/rust.yml)
[![Latest release](https://img.shields.io/github/v/release/las-pinter/tarragon?label=release&color=e06540)](https://github.com/las-pinter/tarragon/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![Platform: Linux, Windows](https://img.shields.io/badge/platform-Linux%20%7C%20Windows-informational)](#install)

[**Download**](https://github.com/las-pinter/tarragon/releases/latest) ·
[Features](#features) ·
[Screenshots](#screenshots) ·
[Quick start](#quick-start) ·
[Build from source](#build-from-source)

<img src="docs/screenshots/hero.png" alt="Tarragon's Gallery shows a folder of paintings as thumbnails. The Library tree and Favorites are on the left. The selected painting fills the Preview panel on the right." width="100%">

</div>

## Why Tarragon

Point Tarragon at a folder and start browsing. No importing, no copying, no
catalog to keep in sync: your files stay where they are on your disk.
Thumbnails are cached, so a folder you have seen opens instantly the next
time.

## Features

- **Every format artists use.** JPEG, PNG, WebP, TIFF, PSD, and PSB, plus
  Krita (KRA) and Clip Studio (CLIP) files.
- **PSD preview without Photoshop.** Layered PSD and PSB files show in the
  Preview panel with their size, dimensions, and format.
- **Find by color.** Tarragon finds the dominant colors of each image. Click a
  swatch to filter the folder, or every folder you have opened.
- **Your own tags.** Tag one image or many at once, filter by tag, and rename
  or delete tags in Manage tags.
- **Favorites.** Pin the folders you use most to the sidebar. Drag to reorder.
- **Inspiration Canvas.** Collect images on a free board for a moodboard or a
  reference sheet. Move, resize, rotate, and crop them; add text, sticky
  notes, arrows, and pen strokes, and reshape them later; paste image links;
  export the board as a PNG. Canvases save on their own.
- **Open in your editor.** Double-click to open a file in the app your system
  uses for it, such as Krita, GIMP, or Photoshop. The arrow next to Open lists
  the other apps.
- **File operations.** Rename, duplicate, copy, paste, and delete. Delete moves
  files to the Trash, or you can delete them permanently. Copy and paste work
  with your file manager.
- **Search and sort.** Search by file name; sort by name or date.
- **Made for long sessions.** A calm dark theme that keeps the focus on your
  images.

## Screenshots

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/color-filter.png" alt="The blue color swatch is on in All images. The grid shows only the blue paintings and prints, and Hokusai's Great Wave fills the Preview panel.">
      <p align="center"><b>Filter by color</b> across every folder you have opened.</p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/tags.png" alt="The figures tag filter shows eight paintings. The selected painting shows its tags, figures and palette, under the preview.">
      <p align="center"><b>Tag your references</b> and filter by tag.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/psd-preview.png" alt="A layered PSD file is selected in the studies folder. The Preview panel shows the composited image with its size and format.">
      <p align="center"><b>Preview layered PSD files</b> without opening an editor.</p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/multi-select.png" alt="Six paintings are selected in the grid. The Preview panel shows them as a mosaic with Edit tags and Open all buttons.">
      <p align="center"><b>Select many</b> to tag or open them together.</p>
    </td>
  </tr>
  <tr>
    <td colspan="2" valign="top">
      <img src="docs/screenshots/canvas.png" alt="The Inspiration Canvas shows a board titled Harbor at dusk, with six artworks, two sticky notes, and an arrow. The image strip on the left lists the pictures of a folder.">
      <p align="center"><b>Build moodboards</b> on the Inspiration Canvas, then export them as PNG.</p>
    </td>
  </tr>
</table>

## Install

Linux is the supported platform. The Windows build is a preview: it is not
fully supported and may have rough edges. Each download has a `.sha256` file
on the
[GitHub Releases](https://github.com/las-pinter/tarragon/releases) page.

### Linux

Install Tarragon for your user. It needs no root password:

```sh
curl -fsSL https://raw.githubusercontent.com/las-pinter/tarragon/main/install.sh | sh
```

The script downloads the latest release, checks its SHA-256 checksum, and
adds Tarragon to your applications menu. Start it from there, or with
`tarragon` in a terminal. The first install asks whether you have a portable
copy, and copies its tags, canvases, and settings when you name its folder.

- **Update.** Tarragon looks for a new version once a day and shows a bar with
  an **Update** button. Nothing installs without your click, and you can turn
  the check off in Preferences. A check that gets no answer is repeated every
  hour. In a terminal, run `tarragon update`.
- **Go back.** `tarragon update --rollback` returns to the version before.
- **Uninstall.** `tarragon uninstall` removes the program and keeps your tags,
  canvases, and settings.

Tarragon needs a few system packages at run time. See
[Runtime packages](docs/build.md#runtime-packages) for the list.

<details>
<summary><b>Portable copy</b></summary>

Download `tarragon-0.9.0-linux-x86_64-portable.zip` and its `.sha256` file.
Then run:

```sh
sha256sum -c tarragon-0.9.0-linux-x86_64-portable.zip.sha256
unzip tarragon-0.9.0-linux-x86_64-portable.zip
cd tarragon-0.9.0-linux-x86_64-portable
./tarragon
```

The `data/` folder in the zip turns on portable mode: Tarragon keeps its
database in that folder, next to the program. A portable copy does not update
itself; it shows a link to the new version.

The installer can copy the data of a portable copy. Close Tarragon, and give
the folder when the installer asks, or name it in the command. The portable
copy does not change:

```sh
curl -fsSL https://raw.githubusercontent.com/las-pinter/tarragon/main/install.sh | sh -s -- --import FOLDER
```

</details>

### Windows (preview)

Download `tarragon-0.9.0-windows-x86_64-portable.zip` and its `.sha256` file.
Compare the two hashes, then extract the zip and run `tarragon.exe`:

```powershell
(Get-FileHash tarragon-0.9.0-windows-x86_64-portable.zip -Algorithm SHA256).Hash.ToLower()
Get-Content tarragon-0.9.0-windows-x86_64-portable.zip.sha256
Expand-Archive tarragon-0.9.0-windows-x86_64-portable.zip -DestinationPath .
.\tarragon-0.9.0-windows-x86_64-portable\tarragon.exe
```

The `data/` folder turns on portable mode, the same as on Linux. The build is
unsigned, so Windows SmartScreen may warn; choose **More info → Run anyway**.
It needs no Visual C++ Redistributable. The app opens without a console
window, so command-line output such as `--version` or an error message is not
shown in a terminal. Tarragon asks GitHub once a day for a new version and
shows a link to it, and repeats a check without an answer every hour; you can
turn this off in Preferences.

## Quick start

1. Launch Tarragon. You see the Library, Gallery, and Preview panels.
2. Choose **File → Open Folder...** and pick a folder with images.
3. Click a thumbnail to preview it. Double-click to open it in your editor.

You can also name a folder on the command line: `tarragon <folder>`. When
Tarragon is already running, the folder opens in that window.

<details>
<summary><b>More tips</b></summary>

- **Open with another app.** Use the Open button under the preview; its arrow
  lists the other apps. Right-click a thumbnail for more actions.
- **Tag images.** Right-click an image and choose **Add tag...**, or use the
  **+ Tag** button in the Preview panel. With several images selected, click
  **Edit tags** under the preview; **Open all** opens them together.
- **Filter by color.** Click a swatch above the grid. Click it again, or the
  x on its chip, to drop that filter. **Clear** drops every filter.
- **Favorites.** Select a folder and choose **Add current folder** under
  Favorites. Drag a favorite to reorder the list, or right-click it and
  choose **Remove**.
- **Canvases.** Switch to **Canvases** in the top bar and click **+ New** to
  start a board, or drop a picture on the empty board. Drag pictures from the
  image strip, or right-click images in the Gallery and choose **Add to
  canvas**. Add an image link with **+ Link**, the board's right-click menu,
  or Ctrl+V. Double-click a label or note to edit it. Drag a corner handle to
  resize an item, or an end handle to move one end of an arrow or a line.
  **Export PNG** saves the board or the selection.
- **Drag files out.** Drag a selected thumbnail to take the whole selection
  along, or any other thumbnail to take only that file. The app you drop the
  files on decides whether to open, copy, or move them. Press Escape to cancel.
- **Copy and paste.** On Linux, copied files stay on the clipboard while
  Tarragon runs.

</details>

## Build from source

```sh
git clone https://github.com/las-pinter/tarragon.git
cd tarragon
cargo build --release
```

The binary is at `target/release/tarragon`. See [docs/build.md](docs/build.md)
for the toolchain and the other build steps.

## Feedback

Tarragon does not take pull requests. To ask for a feature or report a bug,
please open an [issue](https://github.com/las-pinter/tarragon/issues). See
[CONTRIBUTING.md](CONTRIBUTING.md).

## License

Tarragon is released under the MIT license. See [LICENSE](LICENSE).

The artworks in the screenshots are in the public domain, from the
[Art Institute of Chicago](https://www.artic.edu/open-access) open access
collection: works by Hokusai, Hiroshige, Monet, Cézanne, Seurat, Renoir,
Cassatt, Degas, Caillebotte, and others.

<details>
<summary><b>Attribution chart</b></summary>

![Share of AI and human lines](assets/attribution.svg)

Lines are counted with `git blame` over the tracked text files. A line is AI
when its commit heading starts with `ai:` (or the older `ai-`). Every other
line is human, and lines not yet committed count as human. Files under the
top-level `assets/` folder and binary files are left out. The command
`cargo xtask attribution` makes the chart. It is refreshed before each release.

</details>
