# Verano 6 (V6)

A native desktop planning and scheduling app, written in Rust. It opens P6 XER exports, calculates the schedule with its own critical path engine, and saves back to XER.

V6 is built clean-room, from publicly documented methods and formats only: CPM scheduling and the XER text format. It contains no Oracle code.

![V6 main window](docs/screenshot.png)

## Layout

| Crate | What it does |
|---|---|
| `crates/v6-core` | Data model (project, WBS, activities, relationships, constraints, resources, assignments) and working-day calendars |
| `crates/v6-cpm` | Scheduling engine: forward/backward pass, FS/SS/FF/SF with lags, constraints, progress against the data date, total/free float, critical path, loop detection; level-of-effort and WBS-summary activities; resource usage and leveling; schedule health checks; comparison against reference dates |
| `crates/v6-xer` | XER reader/writer. Keeps every table it reads; saving changes only the fields V6 calculates or edits |
| `crates/v6-app` | The desktop app (`egui`/`eframe`, GPU rendered): WBS-grouped activity table, Gantt chart, details panel, P6 comparison, schedule checks |

## Scheduling options

V6 follows the scheduling behaviour that Oracle describes in its public P6 Professional documentation. Only the documented behaviour was used: no text or code was copied. **Schedule → Schedule options** sets:

- **Progressed activities:** retained logic (remaining work waits for its predecessors) or progress override (it carries on from the data date). Actual dates is treated like progress override for now.
- **Critical activities:** total float at or below a limit, or the longest path (activities finishing at the project finish and every activity that drives them).
- **Total float:** start float, finish float, or the smaller of the two.
- **Lag calendar:** the predecessor's (the default, as in P6), the successor's, a 24-hour calendar (every day), or the project default.
- **Start-to-start lag:** counted from the predecessor's early start minus the lag already used (the default, as in P6), or from its actual start.
- **Must finish by:** late dates are calculated back from this date.
- **Open-ended activities critical:** an activity with no successor gets no float beyond its own finish.
- **Expected finish dates:** work finishes on its expected finish date.

Files from P6 open with the options stored in the export (the PROJECT and SCHEDOPTIONS tables). Saving writes back only the options you changed.

V6 also schedules these the way P6 describes them:

- **Level of effort:** spans from the work linked to its start to the work linked to its finish. It never drives other activities.
- **WBS summary:** spans the activities in its WBS element and below. Its own relationships are ignored.
- **As late as possible:** uses up the activity's free float.
- **Mandatory constraints on non-working days:** the early date moves forward and the late date moves back.
- **Suspend and resume dates:** the gap counts as non-working time.

**Schedule → Check schedule** runs the usual health checks, each against a target percentage. The checks cover missing logic, hard and soft constraints, long durations, lags and float, the share of finish-to-start links, positive and negative lags, invalid progress dates, work with no resource, and negative float. Click **Fail** to jump to the activities.

## Resources and leveling

Resources (labour, equipment, material) and assignments are read from P6's RSRC, RSRCRATE and TASKRSRC tables. Units mean how many work at once, P6's quantity per hour (1 = one full-time person).

**Level resources** uses a serial schedule-generation method. Activities are placed in priority order, each at the earliest day where every levelled resource stays within its limit. Started work and mandatory constraints are never moved, and neither are level-of-effort and WBS-summary activities. **Leveling options** set the priorities: any of early or late start, early or late finish, total float or activity ID, ascending or descending. Ties go to late start, total float, early start and ID. The options also choose which resources to level and can limit delays to an activity's total float. Within float, they can keep a minimum amount of float and let resources go over their limit by a set percentage before an activity is reported as unresolved. These settings are read from and saved to P6's SCHEDOPTIONS and RSRCLEVELLIST tables.

After leveling, late dates and float follow the levelled order, as in P6. Each delayed activity is treated as following the activity on the same resource that freed it up.

The **Resource usage** panel shows a daily histogram on the Gantt timeline, with overloaded days in red.

![Leveling](docs/leveling.png)

## Build and run

The Rust toolchain lives in `../.tools`, so nothing is installed system-wide.

```sh
. ./.envrc.sh                      # use the project-local Rust
cargo test --workspace             # engine, calendar and XER tests
cargo run --release -p v6-app      # start the app
./scripts/bundle-macos.sh          # build dist/Verano 6.app
```

Command-line options: `v6 [file.xer] [--demo] [--select ACTIVITY_ID] [--level] [--resources] [--window options|level|checks] [--screenshot out.png]`, and `v6 --write-sample out.xer` writes the demo project.

## Checking against P6

An XER exported from P6 contains P6's own calculated dates. V6 recalculates the schedule and compares its answers with P6's (**Schedule → Compare with P6 dates**). Every real export becomes a test case. To check every project in a file from the command line:

```sh
cargo run -p v6-xer --example compare_xer -- file.xer [mismatches-to-show] [--level]
```

Use `--level` when P6 levelled the file before exporting.

The first public P6 export tested is the workshop file from Packt's P6 courses (MIT licence, not included here). It holds 12 projects with activities, covering logic, constraints, two calendars, progress updates (retained logic and progress override) and a levelled schedule. V6 matches P6's early dates, late dates and total float on 9 of the 12 projects. The other three differ only through known limits:

- Two copies of a schedule with a 1.5-day remaining duration. V6 works in whole days.
- One schedule with no relationships, where unlinked milestones sit at the day boundary.

## How REA fits in

[REA (Reverse Engineer Anything)](https://github.com/morluto/rea) is an open-source MCP toolkit for analysing how software works at the binary level. It was the starting point for this project.

1. **Set up.** REA was cloned and built from source in the workspace next to this repo, with a project-local Node.js. It was registered with Claude Code through a project-scoped `.mcp.json`, so nothing was installed system-wide.
2. **Inspected the installer.** The P6 setup file turned out to be a small Oracle launcher that downloads the program from a company Oracle Cloud tenant. The P6 program itself was never available for analysis.
3. **Decided not to decompile P6.** P6 is licensed Oracle software, and its terms prohibit reverse engineering. Code derived from it would also put V6 at risk. REA was therefore **not used to analyse P6's code**, and V6 contains nothing taken from it.
4. **Followed PhotoCraft's clean-room approach instead.** Like [PhotoCraft](https://github.com/storytold/photocraft), an open-source clean-room Photoshop alternative, V6 is built from public knowledge only: textbook CPM scheduling and the documented XER export format.
5. **Checks behaviour from the outside, not the code.** V6 compares its results with the dates P6 writes into its own XER exports, the way PhotoCraft compares its renders with Photoshop's output.

Because REA was never needed to build V6, it has since been removed from the workspace. V6 has no dependency on it.

## Current limits (v1)

- Scheduling works in whole working days; P6 works in hours. Durations are converted using the calendar's hours per day, so part-day durations (such as 1.5 days) round up.
- A milestone with no relationships sits at the day boundary. Its date can then differ from P6's by a day, and its float by one.
- P6 XML files are not read yet; only XER.
- "Actual dates" progress logic is scheduled like progress override.
- Multiple float paths, driving/non-driving resources, resource-dependent activities on resource calendars and external (cross-project) links are not supported yet.
- Leveling has no activity-priority field yet. A P6 priority list that sorts on it is read without that entry.
- Schedule check targets are V6 defaults. The baseline checks (late activities, BEI) need baselines, which V6 doesn't support yet.
- Leveling uses a constant limit per resource and the activity's calendar. Resource calendars, curves and time-varying limits are not used yet.
- Costs and baselines are not yet supported.
- XER files created from scratch in V6 have not yet been tested for import into P6. Files that came from P6 keep all their original tables.

## Disclaimer

V6 is an independent project. It is not affiliated with, endorsed by or sponsored by Oracle. Oracle, Primavera and P6 are trademarks of Oracle and/or its affiliates; they are used here only to describe file-format compatibility.
