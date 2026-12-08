# Changelog

## [Unreleased]

## [0.1.0] - 2026-12-08

First public release.

### Features
- Open Primavera P6 XER exports (several projects per file), schedule them with the critical path method, and save back to XER, keeping every table V6 doesn't use.
- FS/SS/FF/SF links with lags, work calendars, constraints, progress (retained logic and progress override), total and free float, longest path, level-of-effort and WBS-summary activities.
- Resource usage histogram and resource leveling with P6-style priorities and settings.
- Add, delete and edit activities and relationships; loops are refused.
- Filters (critical, milestones, status, negative float, 4-week look-ahead) and search.
- Schedule health checks and comparison with the dates P6 stored in the file.
- Undo and redo for every edit (⌘Z / Ctrl+Z, ⇧⌘Z / Ctrl+Y).
- Baselines: set and clear, baseline bars, finish-variance column, stored next to the XER.
- Editable primary and secondary constraints, saved back to the XER.
- Calendars window: work week, hours per day, holidays and work-day exceptions; per-activity calendar choice. Saved to XER.
- Activity codes: read, edit and save (ACTVTYPE, ACTVCODE, TASKACTV); the demo project has Responsibility and Floor codes.
- Print and Export PDF (A4, A3, Letter, Tabloid): title block, timescale, bars, baseline, legend, page numbers; also `--pdf` on the command line. Built-in PDF writer, no new dependencies.
- Built-in help (F1) with 12 topics, a Help menu (website, report a problem, about), a friendlier start screen and toolbar tooltips.
- P6 XML import: every project in the file, with calendars (working hours and holidays), WBS, activities, relationships, constraints, resources, assignments, activity codes, schedule options and leveling settings. Saving writes a new XER; the XML is never overwritten.
- Group by WBS, activity code, float path or nothing; sort by start, finish, float, ID, name or duration.
- Part-day durations can be typed in the details pane (such as 1.5 d) and are saved to the XER in hours, remaining durations of activities in progress included.
- P6 calendar work times: each weekday's and each exception's hours (for example 07:00–17:00 Monday to Thursday, or a Saturday morning) are read from XER and P6 XML and scheduled exactly. Editing the work week or hours in the Calendars window replaces them with one block from 08:00.
- Resource calendars: resource-dependent activities are scheduled, counted and leveled on their resource's calendar (RSRC clndr_id is read and saved).
- Multiple float paths (by total or free float, up to N paths, ending at any activity), read from and saved to the XER's schedule options and TASK float path fields.
- Scheduling works in half hours, as P6 works in hours. Part-day durations and lags keep P6's exact hours and show as decimals (1.5d); unlinked milestones sit at the start or end of the day as in P6; negative lags keep their part days. All 12 projects of a public P6 training file match P6, from XER and from P6 XML.
- Links between projects: links to activities in other projects hold activities through their external early start and late finish dates, as in P6 — the dates P6 stored, or worked out from the other project's last P6 dates when it's in the same file. The details pane lists the links and dates, saving keeps them, and "Ignore relationships to and from other projects" is read, edited and saved.
- The resource histogram counts part-day work as its share of each day.

### Performance (20,000 activities, Apple-silicon laptop)
- CPM schedule 35 ms, leveling 245 ms, open 43 ms, save 31 ms. Time grows linearly with size.

### Robustness
- Damaged XER and P6 XML files never crash the app: thousands of random corruptions are tested on every change. Saves are atomic.

### Platforms
- macOS 11+ universal DMG (Apple silicon and Intel), Windows 10+ x64 zip, and Linux x64 archive (glibc 2.35+, X11 or Wayland). Builds are not code-signed yet.
