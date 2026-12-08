//! Primavera P6 XML (APIBusinessObjects) import.
//!
//! The XML is translated into the XER tables that V6 already reads
//! (CALENDAR, PROJECT, PROJWBS, TASK, TASKPRED, RSRC, RSRCRATE, TASKRSRC,
//! ACTVTYPE, ACTVCODE, TASKACTV), so every project in the file loads the
//! same way as from an XER export. Durations, lags and float are in hours in
//! both formats.

use crate::calendar::to_clndr_data;
use crate::xml::{self, Element};
use crate::{Encoding, Table, XerError, XerFile};
use chrono::{Days, NaiveDate};
use std::collections::HashSet;
use v6_core::Calendar;

/// Whether these bytes look like a P6 XML file rather than an XER.
pub fn is_p6_xml(bytes: &[u8]) -> bool {
    let start = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let head = String::from_utf8_lossy(&start[..start.len().min(2048)]);
    let t = head.trim_start();
    t.starts_with('<') && head.contains("APIBusinessObjects")
}

/// "2026-01-14T08:00:00" → "2026-01-14 08:00" (XER's format).
fn date(v: Option<&str>) -> String {
    let Some(v) = v else { return String::new() };
    let v = v.trim();
    match v.split_once('T') {
        Some((d, t)) => format!("{d} {}", t.get(..5).unwrap_or("00:00")),
        None => v.to_string(),
    }
}

fn text(v: Option<&str>) -> String {
    v.unwrap_or("").to_string()
}

/// A table being filled row by row, by field name.
struct Builder(Table);

impl Builder {
    fn new(name: &str, fields: &[&str]) -> Self {
        Self(Table::new(name, fields))
    }
    fn row(&mut self, values: &[(&str, String)]) {
        let i = self.0.rows.len();
        self.0.rows.push(vec![String::new(); self.0.fields.len()]);
        for (f, v) in values {
            self.0.set(i, f, v.clone());
        }
    }
}

fn task_type(v: Option<&str>) -> &'static str {
    match v.unwrap_or("") {
        "Resource Dependent" => "TT_Rsrc",
        "Level of Effort" => "TT_LOE",
        "Start Milestone" => "TT_Mile",
        "Finish Milestone" => "TT_FinMile",
        "WBS Summary" => "TT_WBS",
        _ => "TT_Task",
    }
}

fn status(v: Option<&str>) -> &'static str {
    match v.unwrap_or("") {
        "In Progress" => "TK_Active",
        "Completed" => "TK_Complete",
        _ => "TK_NotStart",
    }
}

fn constraint(v: Option<&str>) -> &'static str {
    match v.unwrap_or("").to_ascii_lowercase().as_str() {
        "start on" => "CS_MSO",
        "start on or after" => "CS_MSOA",
        "start on or before" => "CS_MSOB",
        "finish on" => "CS_MEO",
        "finish on or after" => "CS_MEOA",
        "finish on or before" => "CS_MEOB",
        "mandatory start" => "CS_MANDSTART",
        "mandatory finish" => "CS_MANDFIN",
        "as late as possible" => "CS_ALAP",
        _ => "",
    }
}

fn rel_type(v: Option<&str>) -> &'static str {
    match v.unwrap_or("") {
        "Start to Start" => "PR_SS",
        "Finish to Finish" => "PR_FF",
        "Start to Finish" => "PR_SF",
        _ => "PR_FS",
    }
}

fn rsrc_type(v: Option<&str>) -> &'static str {
    match v.unwrap_or("") {
        "Nonlabor" => "RT_Equip",
        "Material" => "RT_Mat",
        _ => "RT_Labor",
    }
}

/// Whether a day element has any work time.
fn has_work(day: &Element) -> bool {
    fn any_work(e: &Element) -> bool {
        e.name == "WorkTime" && (e.get("Start").is_some() || e.get("Finish").is_some())
            || e.children.iter().any(any_work)
    }
    any_work(day)
}

/// A day's work from its `WorkTime` periods: the first start and the total
/// hours. P6 writes period ends as 15:59 for 16:00.
fn work_time(day: &Element) -> Option<(f64, f64)> {
    let hour = |t: &str| {
        let mut it = t.trim().split(':').map(|p| p.parse::<f64>().ok());
        let (h, m) = (it.next()??, it.next().flatten().unwrap_or(0.0));
        let m = if m >= 59.0 { 60.0 } else { m };
        (0.0..=24.0).contains(&h).then_some(h + m / 60.0)
    };
    let mut first: Option<f64> = None;
    let mut total = 0.0;
    for w in day.all("WorkTime") {
        let (Some(s), Some(f)) = (
            w.get("Start").and_then(hour),
            w.get("Finish").and_then(hour),
        ) else {
            continue;
        };
        let len = if f > s { f - s } else { f + 24.0 - s };
        first = Some(first.map_or(s, |x: f64| x.min(s)));
        total += len.min(24.0);
    }
    first.map(|s| (s, total.min(24.0))).filter(|w| w.1 > 0.0)
}

fn weekday_index(name: &str) -> Option<usize> {
    Some(match name {
        "Monday" => 0,
        "Tuesday" => 1,
        "Wednesday" => 2,
        "Thursday" => 3,
        "Friday" => 4,
        "Saturday" => 5,
        "Sunday" => 6,
        _ => return None,
    })
}

fn calendar(e: &Element, cid: u64) -> Calendar {
    let mut c = Calendar::standard(cid);
    c.name = e.get("Name").unwrap_or("Calendar").into();
    if let Some(h) = e
        .get("HoursPerDay")
        .and_then(|h| h.parse::<f64>().ok())
        .filter(|h| h.is_finite() && *h > 0.0 && *h <= 24.0)
    {
        c.hours_per_day = h;
    }
    let mut times = v6_core::calendar::WorkTimes::default();
    if let Some(week) = e.child("StandardWorkWeek") {
        let mut days = [false; 7];
        let mut seen = false;
        for d in week.all("StandardWorkHours") {
            if let Some(i) = d.get("DayOfWeek").and_then(weekday_index) {
                days[i] = has_work(d);
                if let Some(w) = work_time(d) {
                    times.week[i] = w;
                }
                seen = true;
            }
        }
        if seen {
            c.work_week = days;
        }
    }
    // P6 names the list HolidayOrExceptions; accept the shorter name too.
    if let Some(ex) = e
        .child("HolidayOrExceptions")
        .or_else(|| e.child("HolidayExceptions"))
    {
        for h in ex.all("HolidayOrException") {
            let Some(d) = h
                .get("Date")
                .and_then(|d| NaiveDate::parse_from_str(d.get(..10).unwrap_or(d), "%Y-%m-%d").ok())
            else {
                continue;
            };
            // A range of days (Date … EndDate) when given.
            let end = h
                .get("EndDate")
                .and_then(|d| NaiveDate::parse_from_str(d.get(..10).unwrap_or(d), "%Y-%m-%d").ok())
                .filter(|e| *e >= d && (*e - d).num_days() < 3660)
                .unwrap_or(d);
            let work = has_work(h);
            let hours = work_time(h);
            let mut day = d;
            while day <= end {
                c.exceptions.insert(day, work);
                if let (true, Some(w)) = (work, hours) {
                    times.days.insert(day, w);
                }
                day = day
                    .checked_add_days(Days::new(1))
                    .unwrap_or(end + Days::new(1));
            }
        }
    }
    if (0..7).all(|i| !c.work_week[i] || times.week[i].1 > 0.0)
        && times.week.iter().any(|w| w.1 > 0.0)
    {
        c.work_times = Some(times);
        c.simplify_work_times();
    }
    c
}

/// Convert a P6 XML document into an XER file in memory.
/// A P6 XML yes/no ("1"/"0") as an XER flag.
fn yn(v: Option<&str>) -> String {
    match v.map(str::trim) {
        Some("1") | Some("true") => "Y".into(),
        Some("0") | Some("false") => "N".into(),
        _ => String::new(),
    }
}

/// P6 XML PriorityList, e.g. `(0||early_start_date(sort_type|ASC|…)())`,
/// in the XER LevelPriorityList form (`early_start_date,/ASC` entries
/// separated by DEL characters).
fn priority_list(v: &str) -> String {
    let mut out = String::new();
    let mut rest = v;
    while let Some(i) = rest.find("||") {
        rest = &rest[i + 2..];
        let field: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let desc = rest
            .split(')')
            .next()
            .is_some_and(|args| args.contains("sort_type|DESC"));
        if !field.is_empty() {
            out.push_str(&field);
            out.push_str(if desc { ",/DESC" } else { ",/ASC" });
            out.push('\u{7f}');
        }
    }
    out.push_str("\u{7f}\u{7f}");
    out
}

/// A project's ScheduleOptions as SCHEDOPTIONS and RSRCLEVELLIST rows.
fn add_options(opts: &mut Builder, list: &mut Builder, o: &Element, pid: &str) {
    let (retained, overrides) = match o.get("OutOfSequenceScheduleType") {
        Some(t) if t.to_ascii_lowercase().contains("override") => ("N", "Y"),
        Some(t) if t.to_ascii_lowercase().contains("actual") => ("N", "N"),
        _ => ("Y", "N"),
    };
    let resources: Vec<&str> = o
        .get("ResourceList")
        .map(|l| {
            l.split(|c: char| !c.is_ascii_digit())
                .filter(|r| !r.is_empty())
                .collect()
        })
        .unwrap_or_default();
    // Without the list of chosen resources, level them all.
    let all = if resources.is_empty() {
        "Y".into()
    } else {
        yn(o.get("LevelAllResources"))
    };
    let limit = o.get("MaximumMultipleFloatPaths").map(str::trim);
    opts.row(&[
        ("schedoptions_id", pid.into()),
        ("proj_id", pid.into()),
        ("sched_retained_logic", retained.into()),
        ("sched_progress_override", overrides.into()),
        ("sched_float_type", text(o.get("ComputeTotalFloatType"))),
        (
            "sched_calendar_on_relationship_lag",
            text(o.get("RelationshipLagCalendar")),
        ),
        (
            "sched_open_critical_flag",
            yn(o.get("MakeOpenEndedActivitiesCritical")),
        ),
        (
            "sched_use_expect_end_flag",
            yn(o.get("UseExpectedFinishDates")),
        ),
        (
            "sched_lag_early_start_flag",
            yn(o.get("StartToStartLagCalculationType")),
        ),
        (
            "sched_outer_depend_type",
            match yn(o.get("IgnoreOtherProjectRelationships")).as_str() {
                "Y" => "SD_None".into(),
                "N" => "SD_Both".into(),
                _ => String::new(),
            },
        ),
        ("level_within_float_flag", yn(o.get("LevelWithinFloat"))),
        ("level_float_thrs_cnt", text(o.get("MinFloatToPreserve"))),
        (
            "level_over_alloc_pct",
            text(o.get("OverAllocationPercentage")),
        ),
        ("level_all_rsrc_flag", all),
        (
            "LevelPriorityList",
            o.get("PriorityList").map(priority_list).unwrap_or_default(),
        ),
        (
            "enable_multiple_longest_path_calc",
            yn(o.get("MultipleFloatPathsEnabled")),
        ),
        (
            "use_total_float_multiple_longest_paths",
            yn(o.get("MultipleFloatPathsUseTotalFloat")),
        ),
        (
            "limit_multiple_longest_path_calc",
            if limit.is_some() { "Y" } else { "N" }.into(),
        ),
        ("max_multiple_longest_path", text(limit)),
        (
            "key_activity_for_multiple_longest_paths",
            text(o.get("MultipleFloatPathsEndingActivityObjectId")),
        ),
    ]);
    for r in resources {
        let n = list.0.rows.len() + 1;
        list.row(&[
            ("rsrc_level_list_id", n.to_string()),
            ("schedoptions_id", pid.into()),
            ("rsrc_id", r.into()),
        ]);
    }
}

pub fn from_p6_xml(bytes: &[u8]) -> Result<XerFile, XerError> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let source = String::from_utf8_lossy(bytes);
    let root = xml::parse(&source).map_err(XerError::BadXml)?;
    if root.name != "APIBusinessObjects" {
        return Err(XerError::BadXml(format!(
            "expected <APIBusinessObjects>, found <{}>",
            root.name
        )));
    }

    let mut cal = Builder::new(
        "CALENDAR",
        &[
            "clndr_id",
            "default_flag",
            "clndr_name",
            "proj_id",
            "clndr_type",
            "day_hr_cnt",
            "clndr_data",
        ],
    );
    let mut proj = Builder::new(
        "PROJECT",
        &[
            "proj_id",
            "proj_short_name",
            "clndr_id",
            "last_recalc_date",
            "plan_start_date",
            "plan_end_date",
            "critical_path_type",
            "critical_drtn_hr_cnt",
        ],
    );
    let mut opts = Builder::new(
        "SCHEDOPTIONS",
        &[
            "schedoptions_id",
            "proj_id",
            "sched_retained_logic",
            "sched_progress_override",
            "sched_float_type",
            "sched_calendar_on_relationship_lag",
            "sched_open_critical_flag",
            "sched_use_expect_end_flag",
            "sched_lag_early_start_flag",
            "sched_outer_depend_type",
            "level_within_float_flag",
            "level_float_thrs_cnt",
            "level_over_alloc_pct",
            "level_all_rsrc_flag",
            "LevelPriorityList",
            "enable_multiple_longest_path_calc",
            "use_total_float_multiple_longest_paths",
            "limit_multiple_longest_path_calc",
            "max_multiple_longest_path",
            "key_activity_for_multiple_longest_paths",
        ],
    );
    let mut level_list = Builder::new(
        "RSRCLEVELLIST",
        &["rsrc_level_list_id", "schedoptions_id", "rsrc_id"],
    );
    let mut wbs = Builder::new(
        "PROJWBS",
        &[
            "wbs_id",
            "proj_id",
            "seq_num",
            "proj_node_flag",
            "wbs_short_name",
            "wbs_name",
            "parent_wbs_id",
        ],
    );
    let mut rsrc = Builder::new(
        "RSRC",
        &[
            "rsrc_id",
            "rsrc_short_name",
            "rsrc_name",
            "rsrc_type",
            "clndr_id",
        ],
    );
    let mut rate = Builder::new(
        "RSRCRATE",
        &["rsrc_rate_id", "rsrc_id", "max_qty_per_hr", "start_date"],
    );
    let mut atype = Builder::new(
        "ACTVTYPE",
        &["actv_code_type_id", "seq_num", "actv_code_type", "proj_id"],
    );
    let mut acode = Builder::new(
        "ACTVCODE",
        &[
            "actv_code_id",
            "parent_actv_code_id",
            "actv_code_type_id",
            "actv_code_name",
            "short_name",
            "seq_num",
        ],
    );
    let mut task = Builder::new(
        "TASK",
        &[
            "task_id",
            "proj_id",
            "wbs_id",
            "clndr_id",
            "status_code",
            "task_code",
            "task_name",
            "task_type",
            "target_drtn_hr_cnt",
            "remain_drtn_hr_cnt",
            "act_start_date",
            "act_end_date",
            "early_start_date",
            "early_end_date",
            "late_start_date",
            "late_end_date",
            "total_float_hr_cnt",
            "free_float_hr_cnt",
            "cstr_type",
            "cstr_date",
            "cstr_type2",
            "cstr_date2",
            "expect_end_date",
            "suspend_date",
            "resume_date",
            "external_early_start_date",
            "external_late_end_date",
        ],
    );
    let mut pred = Builder::new(
        "TASKPRED",
        &[
            "task_pred_id",
            "task_id",
            "pred_task_id",
            "proj_id",
            "pred_proj_id",
            "pred_type",
            "lag_hr_cnt",
        ],
    );
    let mut trsrc = Builder::new(
        "TASKRSRC",
        &[
            "taskrsrc_id",
            "task_id",
            "proj_id",
            "rsrc_id",
            "target_qty_per_hr",
            "remain_qty_per_hr",
        ],
    );
    let mut tactv = Builder::new(
        "TASKACTV",
        &["task_id", "actv_code_type_id", "actv_code_id", "proj_id"],
    );

    let mut cal_ids = HashSet::new();
    let mut add_calendar = |e: &Element, proj_id: Option<&str>| {
        let Some(cid) = e.get("ObjectId").and_then(|v| v.parse::<u64>().ok()) else {
            return;
        };
        if !cal_ids.insert(cid) {
            return;
        }
        let c = calendar(e, cid);
        cal.row(&[
            ("clndr_id", cid.to_string()),
            (
                "default_flag",
                if e.get("IsDefault") == Some("true") {
                    "Y"
                } else {
                    "N"
                }
                .into(),
            ),
            ("clndr_name", c.name.clone()),
            ("proj_id", text(proj_id)),
            (
                "clndr_type",
                if proj_id.is_some() {
                    "CA_Project"
                } else {
                    "CA_Base"
                }
                .into(),
            ),
            ("day_hr_cnt", format!("{}", c.hours_per_day)),
            ("clndr_data", to_clndr_data(&c)),
        ]);
    };
    let add_codes =
        |types: &mut Builder, codes: &mut Builder, scope: &Element, proj_id: Option<&str>| {
            for t in scope.all("ActivityCodeType") {
                types.row(&[
                    ("actv_code_type_id", text(t.get("ObjectId"))),
                    ("seq_num", text(t.get("SequenceNumber"))),
                    ("actv_code_type", text(t.get("Name"))),
                    ("proj_id", text(proj_id.or(t.get("ProjectObjectId")))),
                ]);
            }
            for c in scope.all("ActivityCode") {
                codes.row(&[
                    ("actv_code_id", text(c.get("ObjectId"))),
                    ("parent_actv_code_id", text(c.get("ParentObjectId"))),
                    ("actv_code_type_id", text(c.get("CodeTypeObjectId"))),
                    ("actv_code_name", text(c.get("Description"))),
                    ("short_name", text(c.get("CodeValue"))),
                    ("seq_num", text(c.get("SequenceNumber"))),
                ]);
            }
        };

    for c in root.all("Calendar") {
        add_calendar(c, None);
    }
    for r in root.all("Resource") {
        let Some(id) = r.get("ObjectId") else {
            continue;
        };
        rsrc.row(&[
            ("rsrc_id", id.into()),
            ("rsrc_short_name", text(r.get("Id"))),
            ("rsrc_name", text(r.get("Name"))),
            ("rsrc_type", rsrc_type(r.get("ResourceType")).into()),
            ("clndr_id", text(r.get("CalendarObjectId"))),
        ]);
        if let Some(max) = r.get("MaxUnitsPerTime") {
            rate.row(&[
                ("rsrc_rate_id", format!("{}", rate.0.rows.len() + 1)),
                ("rsrc_id", id.into()),
                ("max_qty_per_hr", max.into()),
            ]);
        }
    }
    for r in root.all("ResourceRate") {
        if let Some(max) = r.get("MaxUnitsPerTime") {
            rate.row(&[
                ("rsrc_rate_id", format!("{}", rate.0.rows.len() + 1)),
                ("rsrc_id", text(r.get("ResourceObjectId"))),
                ("max_qty_per_hr", max.into()),
                ("start_date", date(r.get("EffectiveDate"))),
            ]);
        }
    }
    add_codes(&mut atype, &mut acode, &root, None);

    let mut projects = 0;
    // Relationships (listed under a project or at the top level), with the
    // project they were found in.
    let mut rels: Vec<(&Element, &str)> = Vec::new();
    // Each activity's project, for links that don't say.
    let act_proj: std::collections::HashMap<&str, &str> = root
        .all("Project")
        .filter_map(|p| Some((p, p.get("ObjectId")?)))
        .flat_map(|(p, pid)| {
            p.all("Activity")
                .filter_map(move |a| Some((a.get("ObjectId")?, pid)))
        })
        .collect();
    for p in root.all("Project") {
        let Some(pid) = p.get("ObjectId") else {
            continue;
        };
        projects += 1;
        let pnum: u64 = pid.parse().unwrap_or(0);
        // The project's own WBS node (P6 keeps the project name there).
        let node = (1u64 << 52) + pnum;
        let o = p.child("ScheduleOptions");
        proj.row(&[
            ("proj_id", pid.into()),
            ("proj_short_name", text(p.get("Id"))),
            ("clndr_id", text(p.get("ActivityDefaultCalendarObjectId"))),
            (
                "last_recalc_date",
                date(p.get("DataDate").or(p.get("PlannedStartDate"))),
            ),
            ("plan_start_date", date(p.get("PlannedStartDate"))),
            ("plan_end_date", date(p.get("MustFinishByDate"))),
            (
                "critical_path_type",
                text(
                    o.and_then(|o| o.get("CriticalActivityPathType"))
                        .or(p.get("CriticalActivityPathType")),
                ),
            ),
            (
                "critical_drtn_hr_cnt",
                text(
                    o.and_then(|o| o.get("CriticalActivityFloatThreshold"))
                        .or(p.get("CriticalActivityFloatLimit")),
                ),
            ),
        ]);
        if let Some(o) = o {
            add_options(&mut opts, &mut level_list, o, pid);
        }
        wbs.row(&[
            ("wbs_id", node.to_string()),
            ("proj_id", pid.into()),
            ("seq_num", "0".into()),
            ("proj_node_flag", "Y".into()),
            ("wbs_short_name", text(p.get("Id"))),
            ("wbs_name", text(p.get("Name").or(p.get("Id")))),
        ]);
        for c in p.all("Calendar") {
            add_calendar(c, Some(pid));
        }
        add_codes(&mut atype, &mut acode, p, Some(pid));
        for w in p.all("WBS") {
            wbs.row(&[
                ("wbs_id", text(w.get("ObjectId"))),
                ("proj_id", pid.into()),
                ("seq_num", text(w.get("SequenceNumber"))),
                ("proj_node_flag", "N".into()),
                ("wbs_short_name", text(w.get("Code"))),
                ("wbs_name", text(w.get("Name"))),
                (
                    "parent_wbs_id",
                    w.get("ParentObjectId")
                        .map_or(node.to_string(), str::to_string),
                ),
            ]);
        }
        for a in p.all("Activity") {
            let Some(aid) = a.get("ObjectId") else {
                continue;
            };
            task.row(&[
                ("task_id", aid.into()),
                ("proj_id", pid.into()),
                (
                    "wbs_id",
                    a.get("WBSObjectId")
                        .map_or(node.to_string(), str::to_string),
                ),
                ("clndr_id", text(a.get("CalendarObjectId"))),
                ("status_code", status(a.get("Status")).into()),
                ("task_code", text(a.get("Id"))),
                ("task_name", text(a.get("Name"))),
                ("task_type", task_type(a.get("Type")).into()),
                ("target_drtn_hr_cnt", text(a.get("PlannedDuration"))),
                ("remain_drtn_hr_cnt", text(a.get("RemainingDuration"))),
                ("act_start_date", date(a.get("ActualStartDate"))),
                ("act_end_date", date(a.get("ActualFinishDate"))),
                (
                    "early_start_date",
                    date(a.get("EarlyStartDate").or(a.get("RemainingEarlyStartDate"))),
                ),
                (
                    "early_end_date",
                    date(
                        a.get("EarlyFinishDate")
                            .or(a.get("RemainingEarlyFinishDate")),
                    ),
                ),
                (
                    "late_start_date",
                    date(a.get("LateStartDate").or(a.get("RemainingLateStartDate"))),
                ),
                (
                    "late_end_date",
                    date(a.get("LateFinishDate").or(a.get("RemainingLateFinishDate"))),
                ),
                ("total_float_hr_cnt", text(a.get("TotalFloat"))),
                ("free_float_hr_cnt", text(a.get("FreeFloat"))),
                (
                    "cstr_type",
                    constraint(a.get("PrimaryConstraintType")).into(),
                ),
                ("cstr_date", date(a.get("PrimaryConstraintDate"))),
                (
                    "cstr_type2",
                    constraint(a.get("SecondaryConstraintType")).into(),
                ),
                ("cstr_date2", date(a.get("SecondaryConstraintDate"))),
                ("expect_end_date", date(a.get("ExpectedFinishDate"))),
                ("suspend_date", date(a.get("SuspendDate"))),
                ("resume_date", date(a.get("ResumeDate"))),
                (
                    "external_early_start_date",
                    date(a.get("ExternalEarlyStartDate")),
                ),
                (
                    "external_late_end_date",
                    date(a.get("ExternalLateFinishDate")),
                ),
            ]);
            // Code assignments nested in the activity.
            for c in a.all("Code") {
                tactv.row(&[
                    ("task_id", aid.into()),
                    ("actv_code_type_id", text(c.get("TypeObjectId"))),
                    ("actv_code_id", text(c.get("ValueObjectId"))),
                    ("proj_id", pid.into()),
                ]);
            }
        }
        for c in p.all("ActivityCodeAssignment") {
            tactv.row(&[
                ("task_id", text(c.get("ActivityObjectId"))),
                ("actv_code_type_id", text(c.get("ActivityCodeTypeObjectId"))),
                ("actv_code_id", text(c.get("ActivityCodeObjectId"))),
                ("proj_id", pid.into()),
            ]);
        }
        rels.extend(p.all("Relationship").map(|r| (r, pid)));
        for r in p.all("ResourceAssignment") {
            trsrc.row(&[
                ("taskrsrc_id", text(r.get("ObjectId"))),
                ("task_id", text(r.get("ActivityObjectId"))),
                ("proj_id", pid.into()),
                ("rsrc_id", text(r.get("ResourceObjectId"))),
                ("target_qty_per_hr", text(r.get("PlannedUnitsPerTime"))),
                (
                    "remain_qty_per_hr",
                    text(
                        r.get("RemainingUnitsPerTime")
                            .or(r.get("PlannedUnitsPerTime")),
                    ),
                ),
            ]);
        }
    }
    if projects == 0 {
        return Err(XerError::NoProject);
    }
    // A link belongs to its successor's project; links between projects
    // are kept for both sides to find.
    rels.extend(root.all("Relationship").map(|r| (r, "")));
    let mut seen = HashSet::new();
    for (r, found_in) in rels {
        if let Some(oid) = r.get("ObjectId")
            && !seen.insert(oid)
        {
            continue;
        }
        let project_of = |field: &str, act: &str| {
            r.get(field)
                .or_else(|| r.get(act).and_then(|a| act_proj.get(a).copied()))
                .unwrap_or(found_in)
        };
        let succ_proj = project_of("SuccessorProjectObjectId", "SuccessorActivityObjectId");
        let pred_proj = project_of("PredecessorProjectObjectId", "PredecessorActivityObjectId");
        pred.row(&[
            ("task_pred_id", text(r.get("ObjectId"))),
            ("task_id", text(r.get("SuccessorActivityObjectId"))),
            ("pred_task_id", text(r.get("PredecessorActivityObjectId"))),
            ("proj_id", succ_proj.into()),
            ("pred_proj_id", pred_proj.into()),
            ("pred_type", rel_type(r.get("Type")).into()),
            ("lag_hr_cnt", text(r.get("Lag").or(Some("0")))),
        ]);
    }
    let mut tables = vec![cal.0, proj.0, wbs.0, rsrc.0, rate.0];
    if !atype.0.rows.is_empty() {
        tables.extend([atype.0, acode.0]);
    }
    tables.extend([task.0, pred.0, trsrc.0]);
    if !opts.0.rows.is_empty() {
        tables.push(opts.0);
    }
    if !level_list.0.rows.is_empty() {
        tables.push(level_list.0);
    }
    if !tactv.0.rows.is_empty() {
        tables.push(tactv.0);
    }
    Ok(XerFile {
        header: "ERMHDR\t19.12\t\tProject\tV6\tV6\tP6 XML import\tProject Management\tUSD".into(),
        tables,
        encoding: Encoding::Utf8,
        crlf: true,
    })
}

/// Read a schedule file: P6 XML or XER, whichever it is.
pub fn read_schedule_file(bytes: &[u8]) -> Result<XerFile, XerError> {
    if is_p6_xml(bytes) {
        from_p6_xml(bytes)
    } else {
        XerFile::parse(bytes)
    }
}
