# Verano 6 (V6)

A native desktop planning and scheduling app, written in Rust. It opens P6 XER exports, calculates the schedule with its own critical path engine, and saves back to XER.

V6 is built clean-room, from publicly documented methods and formats only: CPM scheduling and the XER text format. It contains no Oracle code.

![V6 main window](docs/screenshot.png)

## Layout

| Crate | What it does |
|---|---|
| `crates/v6-core` | Data model (project, WBS, activities, relationships, constraints, resources, assignments) and working-day calendars |
| `crates/v6-cpm` | Scheduling engine: forward/backward pass, FS/SS/FF/SF with lags, constraints, progress against the data date, total/free float, critical path, loop detection; resource usage and leveling; comparison against reference dates |
| `crates/v6-xer` | XER reader/writer. Keeps every table it reads; saving changes only the fields V6 calculates or edits |
| `crates/v6-app` | The desktop app (`egui`/`eframe`, GPU rendered): WBS-grouped activity table, Gantt chart, details panel, P6 comparison, schedule checks |

## Resources and leveling

Resources (labour, equipment, material) and assignments are read from P6's RSRC, RSRCRATE and TASKRSRC tables. Units mean how many work at once, P6's quantity per hour (1 = one full-time person).

**Level resources** uses a serial schedule-generation method. Activities are placed in priority order (late start, then total float, then early start), each at the earliest day where every resource stays within its limit. Started work and mandatory constraints are never moved. **Level within float only** leaves an activity in place, and reports it, when fixing it would delay the project. The **Resource usage** panel shows a daily histogram on the Gantt timeline, with overloaded days in red.

![Leveling](docs/leveling.png)

## Build and run

The Rust toolchain lives in `../.tools`, so nothing is installed system-wide.

```sh
. ./.envrc.sh                      # use the project-local Rust
cargo test --workspace             # engine, calendar and XER tests
cargo run --release -p v6-app      # start the app
./scripts/bundle-macos.sh          # build dist/Verano 6.app
```

Command-line options: `v6 [file.xer] [--demo] [--select ACTIVITY_ID] [--screenshot out.png]`, and `v6 --write-sample out.xer` writes the demo project.

## Checking against P6

An XER exported from P6 contains P6's own calculated dates. V6 recalculates the schedule and compares its answers with P6's (**Schedule → Compare with P6 dates**). Every real export becomes a test case.

## How REA fits in

[REA (Reverse Engineer Anything)](https://github.com/morluto/rea) is an open-source MCP toolkit for analysing how software works at the binary level. It was the starting point for this project.

1. **Set up.** REA was cloned and built from source in the workspace next to this repo, with a project-local Node.js. It was registered with Claude Code through a project-scoped `.mcp.json`, so nothing was installed system-wide.
2. **Inspected the installer.** The P6 setup file turned out to be a small Oracle launcher that downloads the program from a company Oracle Cloud tenant. The P6 program itself was never available for analysis.
3. **Decided not to decompile P6.** P6 is licensed Oracle software, and its terms prohibit reverse engineering. Code derived from it would also put V6 at risk. REA was therefore **not used to analyse P6's code**, and V6 contains nothing taken from it.
4. **Followed PhotoCraft's clean-room approach instead.** Like [PhotoCraft](https://github.com/storytold/photocraft), an open-source clean-room Photoshop alternative, V6 is built from public knowledge only: textbook CPM scheduling and the documented XER export format.
5. **Checks behaviour from the outside, not the code.** V6 compares its results with the dates P6 writes into its own XER exports, the way PhotoCraft compares its renders with Photoshop's output.

REA is still a good fit for analysing open formats and tools, or for checking V6's own release builds (for example `rea audit-release-exposure`).

## Current limits (v1)

- Scheduling works in whole working days; P6 works in hours. Durations are converted using the calendar's hours per day.
- Level-of-effort and WBS-summary activities are scheduled like ordinary tasks.
- As-late-as-possible constraints are ignored.
- Leveling uses a constant limit per resource and the activity's calendar. Resource calendars, curves and time-varying limits are not used yet. After leveling, float comes from logic only.
- Costs and baselines are not yet supported.
- XER files created from scratch in V6 have not yet been tested for import into P6. Files that came from P6 keep all their original tables.

## Disclaimer

V6 is an independent project. It is not affiliated with, endorsed by or sponsored by Oracle. Oracle, Primavera and P6 are trademarks of Oracle and/or its affiliates; they are used here only to describe file-format compatibility.
