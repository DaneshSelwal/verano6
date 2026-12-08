# Changelog

## [Unreleased]

### Added
- Undo and redo for every edit (⌘Z / Ctrl+Z, ⇧⌘Z / Ctrl+Y).
- Baselines: set and clear, baseline bars, finish-variance column, stored next to the XER.
- Editable primary and secondary constraints, saved back to the XER.
- Calendars window: work week, hours per day, holidays and work-day exceptions; per-activity calendar choice. Saved to XER.
- Activity codes: read, edit and save (ACTVTYPE, ACTVCODE, TASKACTV); the demo project has Responsibility and Floor codes.
- Print and Export PDF (A4, A3, Letter, Tabloid): title block, timescale, bars, baseline, legend, page numbers; also `--pdf` on the command line. Built-in PDF writer, no new dependencies.
- Built-in help (F1) with 12 topics, a Help menu (website, report a problem, about), a friendlier start screen and toolbar tooltips.
- P6 XML import (all projects in the file: calendars, WBS, activities, links, constraints, resources, codes). Saving writes a new XER; the XML is never overwritten.
- Group by WBS, activity code, float path or nothing; sort by start, finish, float, ID, name or duration.
- Part-day durations can be typed in the details pane (such as 1.5 d) and are saved to the XER in hours. Remaining durations of activities in progress are now saved too.
- P6 calendar work times: each weekday's and each exception's hours (for example 07:00–17:00 Monday to Thursday, or a Saturday morning) are read from XER and P6 XML and scheduled exactly. Editing the work week or hours in the Calendars window replaces them with one block from 08:00.
- Resource calendars: resource-dependent activities are scheduled, counted and leveled on their resource's calendar (RSRC clndr_id is read and saved).
- Multiple float paths (by total or free float, up to N paths, ending at any activity), read from and saved to the XER's schedule options and TASK float path fields.
- Scheduling now works in half hours, as P6 works in hours. Part-day durations and lags keep P6's exact hours and show as decimals (1.5d); unlinked milestones sit at the start or end of the day as in P6; negative lags no longer lose a day to rounding. All 12 training projects now match P6, up from 9.
- Links between projects: links to activities in other projects hold activities through their external early start and late finish dates, as in P6 — the dates P6 stored, or worked out from the other project's last P6 dates when it's in the same file. The details pane lists the links and dates, saving keeps them, and "Ignore relationships to and from other projects" is read, edited and saved.

### Changed
- A start that P6 would place at the end of one working day and the start of the next (for example a mandatory start on a Saturday) no longer shows a day of negative float.
- Scheduling and leveling work in half hours: two half-day jobs can share a person on one day, and a leveled schedule with no overloads matches the unleveled one exactly. For 20,000 activities, scheduling takes about 35 ms (was 12 ms) and leveling about 245 ms (was 68 ms).
- The resource histogram counts part-day work as its share of each day.

### Fixed
- P6 XML import now reads calendar holidays and exceptions (P6's `HolidayOrExceptions` list) and each project's schedule options: out-of-sequence logic, float type, lag calendar, critical setting, leveling settings with the chosen resources and priorities, and multiple float paths. Links between projects listed under the predecessor's project, or at the top level without project IDs, are no longer lost. All 12 projects of the training XML now match P6, as the XER does.

## [0.1.0] - 2026-12-04

First public release.

### Features
- Open Primavera P6 XER exports (several projects per file), schedule them with the critical path method, and save back to XER, keeping every table V6 doesn't use.
- FS/SS/FF/SF links with lags, work calendars, constraints, progress (retained logic and progress override), total and free float, longest path, level-of-effort and WBS-summary activities.
- Resource usage histogram and resource leveling with P6-style priorities and settings.
- Add, delete and edit activities and relationships; loops are refused.
- Filters (critical, milestones, status, negative float, 4-week look-ahead) and search.
- Schedule health checks and comparison with the dates P6 stored in the file.

### Performance (20,000 activities, Apple-silicon laptop)
- CPM schedule 12 ms, leveling 68 ms, open 40 ms, save 29 ms. Time grows linearly with size.

### Robustness
- Damaged files never crash the app: 20,000 random corruptions tested. Saves are atomic.

### Platforms
- macOS 11+ universal DMG (Apple silicon and Intel), Windows 10+ x64 zip. Builds are not code-signed yet.
