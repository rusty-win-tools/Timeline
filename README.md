<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Timeline: Map events and milestones on a timeline"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Timeline</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Timeline/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Timeline/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Timeline/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Timeline/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#build-and-explore-a-history">Build and explore a history</a> &middot; <a href="#keyboard-shortcuts">Shortcuts</a> &middot; <a href="#files-and-privacy">Privacy</a> &middot; <a href="#build-from-source">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Timeline/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Build a visual history of a project, a trip or a life. Timeline shows the dates **you enter**. It never records computer activity.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Timeline/releases/latest/download/Timeline-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Timeline/releases/latest/download/Timeline-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Timeline/releases/latest/download/Timeline-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Timeline/releases/latest/download/Timeline-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Timeline** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Timeline.exe`. Keep `rusty-timeline-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Timeline.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Timeline-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Timeline/releases/latest/download/SHA256SUMS.txt) from the same release.

Use Windows 10 or 11 with a working graphics driver. No administrator account or sign-in is needed.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

To reuse inputs, drop them into the app first. **Attach last drop** adds up to
64 local paths to a draft. Saving records the paths in plain text, not the files
or unsaved changes. Review the list and use **Open inputs in this view** to send
it through the normal drop handler. Existing format and item limits still apply.
Removing a workset never removes source files.

From Hub or a shortcut, `Timeline.exe --handoff "C:\Example\input"` routes local
paths through the same import flow at startup. Use supported input types only.

## Build and explore a history

1. **Create a timeline** and give it a unique name. Use **Library** to open, duplicate, rename or delete histories.
2. Choose **+ Event** (`Ctrl+N`). Enter a title, select **Milestone** or **Span**, and type a date or use the calendar. Both ends of a span count. Type a new lane name or reuse one; overlapping events stack automatically. Save with `Ctrl+Enter`.
3. Drag the timeline to pan. Roll the wheel **over the ruler** to zoom at the pointer; over the lanes it scrolls vertically. Change the scale from a week to a century, use **Fit**, **Today** or **Go to**, or drag the overview strip when space allows. Diamonds mark milestones; colored underlines mark the actual length of spans.
4. Double-click a free date to add an event there, or double-click an event to edit it. Select one to duplicate or delete it. **Events** provides the same data as a chronological list. Search titles, notes, dates or lanes; combine lane and type filters. Filter to one lane and choose the pencil to rename it or merge it into another.
5. Use **Library** to back up all timelines or export the active one. Keep backups separate from your working files.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+N` / `Ctrl+O` | New timeline / import |
| `Ctrl+F` / `Ctrl+G` | Search / go to date |
| `Left` / `Right`, `−` / `+`, `Home` | Pan, zoom, fit all matches |
| `Enter` / `Delete` | Edit / confirm removal of the selection |
| `Ctrl+Z` / `Ctrl+Y` | Undo / redo up to 32 changes in this session, outside text boxes |
| `Ctrl+B` | Toggle sidebar |

## Files and privacy

- Everything works offline. Data and appearance are local to `%LOCALAPPDATA%\Rusty\Timeline.WinUI`, not the executable folder. `timelines.json` is unencrypted. Changes save automatically. A failed save can be retried; export a JSON backup before closing if the error persists. An unreadable library is not overwritten: move it aside, restore a backup or retry after fixing access.
- Import a Rusty Timeline JSON export or a UTF-8 CSV by dropping **one file** or choosing **Import**. Review it before adding. Imports create new timelines; names in use receive a number. Exports require a new file name.
- Use JSON for lossless backups. CSV is for spreadsheet exchange. Include a header `title,start,end,lane,notes` with `title` and `start` required. Use `YYYY-MM-DD` dates. Blank ends create milestones; blank lanes use `General`. Quote fields containing commas, quotes or newlines. To discourage formula evaluation, CSV export prefixes formula-like text with an apostrophe; it remains on CSV reimport.
- Dates are calendar days in years 0001–9999, not clock times. A library supports 64 timelines, 5,000 events total and 3 MiB of event text. Files are limited to 8 MiB. The app does not synchronize, encrypt data or contact any service. Choosing a shared or cloud-backed folder for exports may expose them to others.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Timeline.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyTimeline.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Timeline.exe` in the build output. Keep `rusty-timeline-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build from source

Use current stable Rust (MSVC), Visual Studio Build Tools with C++ and the Windows SDK, and PowerShell 7. Install the matching Rust target and MSVC libraries for each architecture. The first build needs access to the Cargo dependencies.

```powershell
cargo test --locked
.\release.ps1 -Architecture x64
.\release.ps1 -Architecture arm64
```

The script checks formatting, tests and linting, then produces the self-contained WinUI ZIP under `dist`. Cross-compiled tests must also be run on the target architecture.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
