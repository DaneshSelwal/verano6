<p align="center">
  <img src="assets/icon.png" width="128" alt="Verano 6 icon">
</p>

<h1 align="center">Verano 6</h1>

<p align="center">
  <b>Fast, native project planning and CPM scheduling for Primavera P6 schedules.</b><br>
  Open P6 XER exports, schedule, level and edit them, and save back to XER.
</p>

<p align="center">
  <img alt="macOS" src="https://img.shields.io/badge/macOS-11%2B-black?logo=apple">
  <img alt="Windows" src="https://img.shields.io/badge/Windows-10%2B-0078D6?logo=windows">
  <img alt="Linux" src="https://img.shields.io/badge/Linux-x64-FCC624?logo=linux&logoColor=black">
  <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-green">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2024-orange?logo=rust">
  <img alt="Version" src="https://img.shields.io/badge/version-0.1.0-blue">
  <a href="https://github.com/DaneshSelwal/verano6/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/DaneshSelwal/verano6/actions/workflows/ci.yml/badge.svg"></a>
</p>

<p align="center">
  <b><a href="https://daneshselwal.github.io/verano6/">Website</a></b> ·
  <b><a href="https://github.com/DaneshSelwal/verano6/releases/latest/download/Verano-6-macOS.dmg">Download for macOS</a></b> ·
  <b><a href="https://github.com/DaneshSelwal/verano6/releases/latest/download/Verano-6-Windows-x64.zip">Download for Windows</a></b> ·
  <b><a href="https://github.com/DaneshSelwal/verano6/releases/latest/download/Verano-6-Linux-x64.tar.gz">Download for Linux</a></b>
</p>

![Verano 6 main window](docs/screenshot.png)

---

## Contents

- [Why Verano 6](#why-verano-6)
- [Features](#features)
- [Install](#install)
- [Quick start](#quick-start)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Accuracy against P6](#accuracy-against-p6)
- [Architecture](#architecture)
- [Development](#development)
- [Known limits and roadmap](#known-limits-and-roadmap)
- [Clean-room statement](#clean-room-statement)
- [Legal](#legal)

## Why Verano 6

- **Native and fast.** A single Rust binary with a GPU-rendered interface. It starts instantly, with no database, server or Java runtime.
- **P6-compatible files.** It reads and writes Primavera P6 XER files. Every table and field V6 doesn't use is kept as it was, so a file can go back into P6.
- **Results you can check.** P6 stores its own calculated dates in every XER export. V6 recalculates the schedule and shows activity by activity where its answer differs from P6's.
- **Familiar to P6 users.** It has the same menus (File, Edit, View, Project, Tools) and Activities layout, with WBS bands, critical bars in red, relationship lines and a details pane.

## Features

### Scheduling engine

- Critical path method with forward and backward passes, using FS, SS, FF and SF relationships with positive or negative lags.
- Work calendars with work weeks, holidays and exceptions, read from P6's own calendar data.
- Constraints: start or finish on, on or before, on or after; mandatory start and finish; as late as possible.
- Progress against the data date with **retained logic** or **progress override**, plus actual dates, remaining durations, expected finish dates and suspend/resume.
- Total and free float (start, finish or smallest), critical by float limit or by **longest path**, and open-ended activities as critical.
- Lag calendar options (predecessor, successor, 24-hour or project default) and the start-to-start lag rule, both defaulting to P6's settings.
- Level-of-effort and WBS-summary activities.
- Loop detection that names the activities in the loop.

### Resources and leveling

- Labour, equipment and material resources and their assignments, read from RSRC, RSRCRATE and TASKRSRC.
- **Resource usage** histogram on the Gantt timeline, with overloaded days in red.
- **Resource leveling:**
  - Priorities on early/late start, early/late finish, total float or activity ID, ascending or descending.
  - Choose which resources to level.
  - Level within float, with a minimum float to keep and an over-allocation allowance.
- After leveling, late dates and float follow the levelled order, as in P6. Settings are read from and saved to P6's SCHEDOPTIONS and RSRCLEVELLIST tables.

![Leveling](docs/leveling.png)

![Grouped by activity code](docs/codes.png)

![Multiple float paths](docs/float-paths.png)

### Editing

- **Add and delete activities.**
  - New activities go in the selected activity's WBS and calendar and are numbered the P6 way: same prefix, plus 10.
  - Deleting asks for confirmation and removes the activity's links and resource assignments too.
- **Activity details:**
  - Edit the ID, name, type, original and remaining duration, and resource units.
  - Assign and remove predecessors and successors, and change their type and lag.
  - Driving links are marked. A link that would create a loop is refused.
- **Undo and redo** for every edit (quick edits in a row count as one step).
- **Constraints:** add, change and remove primary and secondary constraints; they are saved back to the XER.
- **Baselines:** *Project → Set baseline* freezes today's dates. Baseline bars appear under the current bars, and the **BL Var** column shows finish variance in days. The baseline is kept in a small `.v6baseline` file next to the XER.
- **Calendars:** *Project → Calendars* edits each calendar's work week, hours per day, holidays and extra work days, and any activity's calendar can be changed in its details. Calendars you don't change keep P6's exact data.
- **Multiple float paths:** *Group by → Float path* splits the work leading to the last activity (or one you pick) into paths, most critical first, ranked by total or free float as in P6. Settings live in *Project → Schedule options* and are saved to the XER with each activity's path and order.
- **Links between projects:** links to activities in other projects hold this project's activities as in P6, through their external early start and late finish dates. V6 uses the dates P6 stored, or works them out from the other project's last P6 dates when it's in the same file. The details pane lists these links and dates, saving keeps them, and *Schedule options* can ignore them as P6 can.
- **Activity codes:** read from P6 (ACTVTYPE, ACTVCODE, TASKACTV), shown and edited in the activity details, and saved back.
- **Group & sort:** group the table by WBS, by any activity code, or not at all; sort by start, finish, total float, ID, name or duration, ascending or descending.
- **Print and PDF:** *File → Print…* (⌘P / Ctrl+P) opens the Gantt chart as a PDF ready to print; *File → Export PDF…* saves it. It prints exactly what the table shows (grouping, sort, filter, collapsed bands) on A4, A3, Letter or Tabloid, with a title block, timescale, baseline bars, legend and page numbers. From the command line: `v6 file.xer --pdf out.pdf [--paper a4] [--group Responsibility]`.
- **Built-in help:** *Help → Verano 6 Help* (F1) covers every feature in short topics, from getting started to troubleshooting. Toolbar buttons explain themselves on hover, and *Help → Report a problem* opens GitHub issues.
- **Filter bar:**
  - All Activities, Critical, Milestones, Not Started, In Progress, Completed, Negative Float and 4-Week Look-ahead.
  - Search by ID or name.
- **Schedule check:** health checks (missing logic, constraints, long durations, lags, float, relationship types, invalid progress, unresourced work, negative float). Each check has a target, and you can jump to the failing activities.

### Files

- **XER import:**
  - Reads projects, WBS, activities, relationships, calendars, resources, assignments, schedule options and leveling settings.
  - When a file holds several projects, V6 asks which one to open. You can switch between them later.
- **XER save:**
  - Writes back only what changed: activities and relationships added, edited or deleted, schedule options and calculated dates.
  - Deleting an activity also deletes its dependent rows in TASKPRED, TASKRSRC, TASKACTV, TASKMEMO, TASKPROC, TASKDOC, TASKFIN, TASKNOTE, PROJCOST and UDFVALUE.
  - Values you didn't touch keep P6's exact text, so part-day durations survive a save.
  - Part-day durations and lags are scheduled in hours and shown as decimals (1.5d), as in P6. You can type part-day durations too; they are saved in hours.
- **New XER files** can be created from schedules built in V6, such as the demo project.
- **P6 XML import:** *File → Open…* also reads P6 XML exports (APIBusinessObjects): calendars with their working hours and holidays, WBS, activities, relationships (including links between projects), constraints, resources, assignments, activity codes, schedule options and leveling settings, for every project in the file. All 12 projects of the training XML match P6, as the XER does. Saving writes a new XER beside the XML; the XML itself is never overwritten.
- Drag and drop an `.xer` or `.xml` file onto the window to open it.

## Install

Download the latest build from [Releases](https://github.com/DaneshSelwal/verano6/releases/latest):

- **macOS 11+** (Apple silicon and Intel): open `Verano-6-macOS.dmg` and drag Verano 6 to Applications. The first time, right-click the app and choose **Open** (builds aren't notarised yet).
- **Windows 10+** (x64): unzip `Verano-6-Windows-x64.zip` and run `Verano6.exe`. If SmartScreen appears, choose **More info → Run anyway**.
- **Linux** (x64, glibc 2.35+ such as Ubuntu 22.04 or later, X11 or Wayland): extract `Verano-6-Linux-x64.tar.gz` and run `./install.sh` in the extracted folder to add Verano 6 to your applications menu (`./install.sh --uninstall` removes it), or just run `./verano6`.

### Build on macOS

Build the app bundle and copy it to Applications:

```sh
./scripts/bundle-macos.sh
```

```sh
ditto "dist/Verano 6.app" "/Applications/Verano 6.app"
```

The script builds for the Mac it runs on (Apple silicon or Intel). Builds aren't notarised yet. The first time you open the app, right-click it in Finder and choose **Open**.

### Build on Windows

You need [Rust](https://rustup.rs) and the Visual Studio C++ Build Tools. Then run, in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1
```

This produces `dist\Verano6\Verano6.exe`, with the app icon and version details built into the `.exe`.

### Build on Linux

Install Rust and the GUI development packages (on Ubuntu: `libxkbcommon-dev libgtk-3-dev libwayland-dev libgl1-mesa-dev`), then run `./scripts/package-linux.sh`. It produces `dist/Verano-6-Linux-x64.tar.gz`.

### From source (any platform)

```sh
cargo run --release -p v6-app
```

## Quick start

1. Open Verano 6 and choose **Open demo project**, or **File → Open…** (or drop an `.xer` or P6 `.xml` file on the window).
2. Press **F9** to schedule. The status bar shows the finish date, the number of critical activities and any resource overloads.
3. Click an activity to see its details. You can edit durations and logic there, and the schedule recalculates as you type.
4. Use **Tools → Compare with P6 dates** to see how V6's dates compare with the ones stored in the file.
5. Use **Tools → Level resources** to remove resource overloads.
6. Use **File → Save** to write the changes back into the same XER file.

## Keyboard shortcuts

| Action | Windows | macOS |
|---|---|---|
| Open | Ctrl+O | ⌘O |
| Save | Ctrl+S | ⌘S |
| Schedule | F9 | F9 |
| Add activity | Insert or Ctrl+N | ⌘N |
| Delete activity | Delete | Delete (⌫) |
| Undo | Ctrl+Z | ⌘Z |
| Redo | Ctrl+Y or Ctrl+Shift+Z | ⇧⌘Z |
| Print | Ctrl+P | ⌘P |
| Help | F1 | F1 |
| Zoom timeline | Ctrl + scroll | ⌘ + scroll |

### Command line

```
v6 [file.xer] [--project SHORT_NAME] [--filter Critical] [--select ACTIVITY_ID]
   [--level] [--resources] [--window options|level|checks] [--screenshot out.png]
v6 [file.xer | --demo] --pdf out.pdf [--paper a4|a3|letter|tabloid] [--group CODE_TYPE|none]
v6 --write-sample out.xer
```

## Accuracy against P6

Every XER exported from P6 contains P6's own calculated dates, which makes it a test case. To check every project in a file:

```sh
cargo run -p v6-xer --example compare_xer -- file.xer [mismatches-to-show] [--level]
```

On the public 12-project training export from Packt's P6 courses (MIT licence, not included in this repository), V6 matches P6's early dates, late dates and total float on **all 12 projects**, including the two with part-day durations and lags and one with unlinked milestones. That file covers logic, constraints, two calendars, progress updates under both progress rules, and a levelled schedule.

The same run also checks that saving a P6 file without edits keeps every activity and relationship.

## Architecture

| Crate | Purpose |
|---|---|
| [`v6-core`](crates/v6-core) | Data model (project, WBS, activities, relationships, constraints, resources, assignments, options) and working-day calendars |
| [`v6-cpm`](crates/v6-cpm) | Scheduling engine, resource usage and leveling, schedule checks, comparison with reference dates |
| [`v6-xer`](crates/v6-xer) | XER reader and writer that keeps every table it reads |
| [`v6-app`](crates/v6-app) | Desktop app built with [egui](https://github.com/emilk/egui)/eframe |

The engine has no UI dependencies and can be used on its own, for example in tests or command-line tools.

## Development

The Rust toolchain lives in `../.tools`, so nothing is installed system-wide.

```sh
. ./.envrc.sh                                # project-local Rust
cargo test --workspace                       # unit and file round-trip tests
cargo clippy --workspace --all-targets       # lints
cargo fmt --check                            # formatting
./scripts/make-icons.sh                      # rebuild icons from assets/icon.svg (macOS)
./scripts/package-macos.sh                   # universal DMG in dist/
cargo run --release -p v6-xer --example stress -- 20000   # time every stage
V6_FUZZ_ROUNDS=5000 cargo test --release -p v6-xer corrupted   # damaged-file fuzz
```

CI runs formatting, Clippy, tests and the fuzz test on macOS, Windows and Linux. Pushing a `v*` tag builds the DMG, the Windows zip and the Linux archive and publishes a GitHub release; changes under `site/` redeploy the [website](https://daneshselwal.github.io/verano6/).

**Performance** (20,000 activities, Apple-silicon laptop): CPM 35 ms, leveling 245 ms (both in half hours), open 40 ms, save 29 ms, growing linearly with size.

| Path | Contents |
|---|---|
| `assets/` | App icon: SVG master, PNG (window icon), ICNS (macOS) and ICO (Windows) |
| `samples/` | Demo project as an XER file |
| `scripts/` | macOS bundle, Windows and Linux packages, and icon scripts |
| `docs/` | Screenshots |

## Known limits and roadmap

- **Time units:** scheduling works in half hours. Each day's working hours come from P6's calendar (start time and length per weekday and per exception); a lunch break is counted as part of one block, which can move a time of day but not a date. Dates are shown without times.
- **Progress rules:** the "Actual dates" progress option is scheduled like progress override.
- **Links between projects:** V6 opens one project at a time, so a link to another project acts through the activity's external dates rather than scheduling both projects together. These links are shown and kept, but can't be added or edited in V6.
- **Resource details:** resource-dependent activities work on their first resource's calendar; each assignment's own calendar, driving/non-driving flags, curves and time-varying limits are not used.
- **Leveling priority:** there's no activity priority field to sort on yet.
- **P6 features not built yet:** costs, user-defined fields, saved layouts, and the EPS/WBS/Resources windows.
- **File formats:** P6 XML is read but not written (saving creates an XER). New XER files created in V6 haven't yet been tested importing into P6.

**Next up:** signed release builds, and checking V6's saved XER files in P6.

## Clean-room statement

Verano 6 is built only from public knowledge: textbook CPM scheduling, the documented XER export format and Oracle's public P6 help pages for behaviour. It contains no Oracle code and was not built by decompiling or reverse engineering P6. Its results are checked from the outside, against the dates P6 writes into its own exports.

An open-source binary-analysis toolkit, [REA](https://github.com/morluto/rea), was considered at the start. The P6 installer turned out to be only a download launcher, and P6's licence forbids reverse engineering, so REA was never used on P6. It has since been removed from the workspace. The approach follows clean-room projects such as [PhotoCraft](https://github.com/storytold/photocraft).

## Legal

Copyright © 2026 Danesh Selwal. Released under the [MIT License](LICENSE).

Verano 6 is an independent project. It is not affiliated with, endorsed by or sponsored by Oracle. Oracle, Primavera and P6 are trademarks of Oracle and/or its affiliates and are used here only to describe file compatibility.
