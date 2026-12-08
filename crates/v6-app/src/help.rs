//! Built-in help: short topics shown in the Help window (F1).

/// A help topic: a title and paragraphs. Paragraphs starting with "• " are
/// shown as list items, and ones starting with "## " as subheadings.
pub struct Topic {
    pub title: &'static str,
    pub body: &'static [&'static str],
}

pub const WEBSITE: &str = "https://daneshselwal.github.io/verano6/";
pub const ISSUES: &str = "https://github.com/DaneshSelwal/verano6/issues";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const TOPICS: &[Topic] = &[
    Topic {
        title: "Getting started",
        body: &[
            "Verano 6 opens Primavera P6 XER files, schedules them with the critical path method, and saves your changes back to the same file.",
            "## Your first five minutes",
            "• Choose File → Open demo project to explore a small office fit-out, or File → Open… (or drop a file on the window) to open your own XER or P6 XML file.",
            "• Press F9 to schedule. The status bar shows the project finish, the number of critical activities and any resource overloads.",
            "• Click an activity to see its details below the chart. Change a duration and watch the dates move.",
            "• Use the Group by, Sort by and Filter boxes above the table to focus on what matters.",
            "• Press ⌘P / Ctrl+P to print the chart, and ⌘S / Ctrl+S to save.",
            "Everything you change can be undone with ⌘Z / Ctrl+Z.",
        ],
    },
    Topic {
        title: "Opening and saving files",
        body: &[
            "## Opening",
            "• File → Open… opens a P6 XER export or a P6 XML file. If the file holds several projects, you choose one; switch later with Project → Projects in this file….",
            "• P6 XML files can't be written back: File → Save saves a new .xer next to them, leaving the XML untouched.",
            "• Damaged or unusual files open as far as possible; values that can't be read are treated as missing rather than stopping the app.",
            "## Saving",
            "• File → Save writes back into the same XER. Only what you changed is rewritten; every table and field Verano 6 doesn't use is kept exactly as P6 wrote it.",
            "• File → Save as XER… saves a copy. Schedules that didn't come from a file (such as the demo) are written as new XER files.",
            "• Saving is atomic: the file is replaced in one step, so a crash or full disk can never leave half a file.",
            "• A baseline, if you set one, is kept in a small .v6baseline file next to the XER.",
        ],
    },
    Topic {
        title: "Scheduling",
        body: &[
            "Press F9 (or Tools → Schedule…) to calculate early and late dates, total and free float, and the critical path.",
            "• Relationships: finish-to-start, start-to-start, finish-to-finish and start-to-finish, with positive or negative lags.",
            "• Progress: activities with actual dates are scheduled from the data date using retained logic or progress override (Project → Schedule options…).",
            "• Critical activities are those with total float at or below the limit, or on the longest path, as set in Schedule options.",
            "• Level-of-effort and WBS-summary activities stretch to cover the work they follow.",
            "• Links to other projects: V6 opens one project at a time, so such a link holds the activity through its external early start or late finish date, as P6 does when the other project is closed. The details pane lists these links (in italics) and dates. Schedule options… can ignore them.",
            "If the schedule has a loop (A → B → A), scheduling stops and the message names the activities in the loop.",
        ],
    },
    Topic {
        title: "Editing activities and links",
        body: &[
            "• Add an activity with Insert or ⌘N / Ctrl+N. It goes in the selected activity's WBS and calendar, numbered the P6 way (same prefix, plus 10).",
            "• Delete with Delete or Backspace. You're asked to confirm; the activity's links and resource assignments go with it.",
            "• In the details pane you can edit the ID, name, type, calendar, durations, constraints, resource units and activity codes. Durations can be part days, such as 1.5 d; they are scheduled and saved in hours.",
            "• Assign predecessors and successors by typing an ID or name in the boxes on the right. Change a link's type and lag in place, or remove it with 🗑. A link that would create a loop is refused.",
            "• Links marked \"driving\" set the successor's date; the others show how much gap they have.",
        ],
    },
    Topic {
        title: "Constraints and calendars",
        body: &[
            "## Constraints",
            "• Each activity can have a primary and a secondary constraint, as in P6: start or finish on, on or before, on or after; mandatory start or finish; as late as possible.",
            "• Type the date as 02-Mar-2026, 2 Mar 2026 or 2026-03-02.",
            "## Calendars",
            "• Project → Calendars… edits each calendar's name, work week, hours per day, holidays and extra work days.",
            "• Change an activity's calendar in its details.",
            "• Calendars you don't change keep P6's exact data when you save.",
            "• Work hours come from P6: each weekday (and each worked exception) can have its own start and length, such as 07:00–17:00 Monday to Thursday. Changing the work week or hours per day replaces them with one block from 08:00.",
        ],
    },
    Topic {
        title: "Baselines",
        body: &[
            "A baseline freezes today's dates so you can see later how far the plan has moved.",
            "• Project → Set baseline records every activity's start and finish.",
            "• Gold bars under the current bars show the baseline; the BL Var column shows finish variance in days (red when late).",
            "• View → Baseline bars turns the bars on or off. Project → Clear baseline removes it.",
        ],
    },
    Topic {
        title: "Resources and leveling",
        body: &[
            "• Resource usage (toolbar or View menu) shows a histogram for the selected resource, with days over its limit in red.",
            "• Project → Leveling options… sets the priorities (by early start, float, ID and so on), which resources to level, and whether to level within float.",
            "• Tools → Level resources delays work until resources are free; Remove leveling puts the schedule back.",
            "• A resource-dependent activity works on its resource's calendar (as in P6); other activities use their own calendar. Hover over a resource in Resource usage to see its calendar.",
            "Set a baseline before leveling to see how much each activity moves.",
        ],
    },
    Topic {
        title: "Group, sort and filter",
        body: &[
            "• Group by: WBS, any activity code (such as Responsibility), float path, or no grouping. Click a band's arrow to collapse it.",
            "• Float path groups the work leading to the project's last activity (or one you choose) into paths, most critical first, as P6's multiple float paths. Set the ranking, number of paths and end activity in Project → Schedule options….",
            "• Sort by: start, finish, total float, activity ID, name or duration. The arrow button switches ascending and descending.",
            "• Filter: critical, milestones, not started, in progress, completed, negative float or a 4-week look-ahead. Type in the search box to find an ID or name.",
            "Printing uses the same grouping, sort and filter.",
        ],
    },
    Topic {
        title: "Printing and PDF",
        body: &[
            "• File → Print… (⌘P / Ctrl+P) opens the Gantt chart as a PDF in your PDF viewer, ready to print.",
            "• File → Export PDF… saves the PDF, for example to email.",
            "• File → Page size chooses A4, A3, Letter or Tabloid (all landscape).",
            "The PDF shows the table and bars exactly as grouped and filtered on screen, with a title block, timescale, legend and page numbers.",
        ],
    },
    Topic {
        title: "Checking against P6",
        body: &[
            "Every XER exported from P6 contains P6's own calculated dates.",
            "• Tools → Compare with P6 dates lists every activity where Verano 6's dates or float differ from P6's.",
            "• Tools → Check schedule… runs health checks: missing logic, hard constraints, long durations, lags, high or negative float, invalid progress and more. Click a result to jump to the activity.",
            "Verano 6 schedules in half hours, as P6 schedules in hours. Part-day durations and lags (such as 12 hours) keep their exact hours and show as decimals like 1.5d.",
        ],
    },
    Topic {
        title: "Keyboard shortcuts",
        body: &[
            "• Open: ⌘O / Ctrl+O",
            "• Save: ⌘S / Ctrl+S",
            "• Print: ⌘P / Ctrl+P",
            "• Schedule: F9",
            "• Add activity: ⌘N / Ctrl+N or Insert",
            "• Delete activity: Delete or Backspace",
            "• Undo: ⌘Z / Ctrl+Z",
            "• Redo: ⇧⌘Z / Ctrl+Y or Ctrl+Shift+Z",
            "• Help: F1",
            "• Zoom the timeline: ⌘ / Ctrl + scroll; pan by dragging the timescale.",
        ],
    },
    Topic {
        title: "Troubleshooting",
        body: &[
            "## \"Cannot schedule: loop\"",
            "The named activities depend on each other in a circle. Remove one of the links in the details pane.",
            "## Dates differ from P6",
            "Check Project → Schedule options… matches the settings used in P6, including the float and critical settings, and that the calendars match.",
            "## macOS says the app can't be opened",
            "Builds aren't notarised yet. Right-click Verano 6 in Applications and choose Open, then Open again.",
            "## Windows SmartScreen warning",
            "Choose More info → Run anyway. Signed builds are planned.",
            "## Something else",
            "Use Help → Report a problem to open an issue on GitHub. Please don't attach files that contain company data.",
        ],
    },
];

#[cfg(test)]
mod tests {
    #[test]
    fn topics_are_complete_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for t in super::TOPICS {
            assert!(seen.insert(t.title), "duplicate topic {}", t.title);
            assert!(!t.body.is_empty(), "{} is empty", t.title);
        }
        assert_eq!(super::TOPICS[0].title, "Getting started");
    }
}
