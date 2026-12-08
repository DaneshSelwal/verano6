//! Mapping between XER tables and the V6 schedule model.

use crate::calendar::{apply_clndr_data, to_clndr_data};
use crate::{Encoding, Table, XerError, XerFile};
use chrono::{Datelike, NaiveDate, NaiveDateTime};
use std::collections::{HashMap, HashSet};
use v6_core::calendar::{next, prev};
use v6_core::{
    Activity, ActivityKind, Assignment, Calendar, CodeType, CodeValue, Constraint, ConstraintKind,
    CriticalBy, ExternalDates, ExternalLink, FloatKind, LagCalendar, LevelKey, LevelSettings,
    MAX_WORK_DAYS, ProgressLogic, Project, ReferenceDates, RelType, Relationship, Resource,
    ResourceKind, Schedule, ScheduleOptions, Status, Wbs,
};
use v6_cpm::ScheduleResult;

const DATE_FMT: &str = "%Y-%m-%d %H:%M";

fn parse_dt(v: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(v.trim(), DATE_FMT)
        .ok()
        .or_else(|| {
            NaiveDate::parse_from_str(v.trim(), "%Y-%m-%d")
                .ok()
                .and_then(|d| d.and_hms_opt(0, 0, 0))
        })
}

/// Dates outside this range are treated as missing (damaged values).
fn in_range(d: NaiveDate) -> bool {
    (1900..=2200).contains(&d.year())
}

fn start_date(v: Option<&str>) -> Option<NaiveDate> {
    v.and_then(parse_dt)
        .map(|t| t.date())
        .filter(|&d| in_range(d))
}

/// A finish at midnight belongs to the previous day.
fn finish_date(v: Option<&str>) -> Option<NaiveDate> {
    v.and_then(parse_dt)
        .map(|t| {
            if t.time() == chrono::NaiveTime::MIN {
                prev(t.date())
            } else {
                t.date()
            }
        })
        .filter(|&d| in_range(d))
}

/// A finite number ("NaN" and "inf" count as missing).
fn num(v: Option<&str>) -> Option<f64> {
    v.and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|x| x.is_finite())
}

fn id(v: Option<&str>) -> Option<u64> {
    v.and_then(|s| s.trim().parse::<u64>().ok())
}

fn constraint_kind(code: &str) -> Option<ConstraintKind> {
    Some(match code {
        "CS_MSO" => ConstraintKind::StartOn,
        "CS_MSOA" => ConstraintKind::StartOnOrAfter,
        "CS_MSOB" => ConstraintKind::StartOnOrBefore,
        "CS_MEO" => ConstraintKind::FinishOn,
        "CS_MEOA" => ConstraintKind::FinishOnOrAfter,
        "CS_MEOB" => ConstraintKind::FinishOnOrBefore,
        "CS_MANDSTART" => ConstraintKind::MandatoryStart,
        "CS_MANDFIN" => ConstraintKind::MandatoryFinish,
        "CS_ALAP" => ConstraintKind::AsLateAsPossible,
        _ => return None,
    })
}

fn read_constraint(kind: Option<&str>, date: Option<&str>) -> Option<Constraint> {
    let kind = kind.and_then(constraint_kind)?;
    let date = if kind.is_finish() {
        finish_date(date)
    } else {
        start_date(date)
    };
    Some(Constraint { kind, date })
}

fn constraint_date(c: &Constraint) -> String {
    match c.date {
        Some(d) if c.kind.is_finish() => fmt_finish(d),
        Some(d) => fmt_start(d),
        None => String::new(),
    }
}

fn constraint_code(k: ConstraintKind) -> &'static str {
    match k {
        ConstraintKind::StartOn => "CS_MSO",
        ConstraintKind::StartOnOrAfter => "CS_MSOA",
        ConstraintKind::StartOnOrBefore => "CS_MSOB",
        ConstraintKind::FinishOn => "CS_MEO",
        ConstraintKind::FinishOnOrAfter => "CS_MEOA",
        ConstraintKind::FinishOnOrBefore => "CS_MEOB",
        ConstraintKind::MandatoryStart => "CS_MANDSTART",
        ConstraintKind::MandatoryFinish => "CS_MANDFIN",
        ConstraintKind::AsLateAsPossible => "CS_ALAP",
    }
}

fn kind_code(k: ActivityKind) -> &'static str {
    match k {
        ActivityKind::Task => "TT_Task",
        ActivityKind::StartMilestone => "TT_Mile",
        ActivityKind::FinishMilestone => "TT_FinMile",
        ActivityKind::LevelOfEffort => "TT_LOE",
        ActivityKind::WbsSummary => "TT_WBS",
        ActivityKind::ResourceDependent => "TT_Rsrc",
    }
}

fn status_code(s: Status) -> &'static str {
    match s {
        Status::NotStarted => "TK_NotStart",
        Status::InProgress => "TK_Active",
        Status::Completed => "TK_Complete",
    }
}

fn rel_code(k: RelType) -> &'static str {
    match k {
        RelType::FinishToStart => "PR_FS",
        RelType::StartToStart => "PR_SS",
        RelType::FinishToFinish => "PR_FF",
        RelType::StartToFinish => "PR_SF",
    }
}

fn flag(v: Option<&str>) -> Option<bool> {
    match v?.trim() {
        "Y" | "y" | "1" => Some(true),
        "N" | "n" | "0" => Some(false),
        _ => None,
    }
}

fn yn(b: bool) -> String {
    if b { "Y".into() } else { "N".into() }
}

// Option codes. Reading is lenient (any spelling that names the choice);
// writing uses the codes below, and only when the value really changed.
fn float_kind(code: &str) -> FloatKind {
    let c = code.to_ascii_lowercase();
    if c.contains("small") || c.contains("min") {
        FloatKind::Smallest
    } else if c == "ft_sf" || c.contains("start") {
        FloatKind::Start
    } else {
        FloatKind::Finish
    }
}

fn float_code(k: FloatKind) -> &'static str {
    match k {
        FloatKind::Start => "FT_SF",
        FloatKind::Finish => "FT_FF",
        FloatKind::Smallest => "FT_SmallestFloat",
    }
}

fn lag_calendar(code: &str) -> LagCalendar {
    let c = code.to_ascii_lowercase();
    if c.contains("pred") {
        LagCalendar::Predecessor
    } else if c.contains("24") {
        LagCalendar::TwentyFourHour
    } else if c.contains("proj") {
        LagCalendar::ProjectDefault
    } else if c.contains("succ") {
        LagCalendar::Successor
    } else {
        LagCalendar::default()
    }
}

fn lag_calendar_code(k: LagCalendar) -> &'static str {
    match k {
        LagCalendar::Successor => "rcal_Successor",
        LagCalendar::Predecessor => "rcal_Predecessor",
        LagCalendar::TwentyFourHour => "rcal_24Hour",
        LagCalendar::ProjectDefault => "rcal_ProjDefault",
    }
}

fn longest_path(code: &str) -> bool {
    let c = code.to_ascii_lowercase();
    c.contains("driv") || c.contains("long")
}

/// P6 field names used in a leveling priority list.
fn level_key(field: &str) -> Option<LevelKey> {
    Some(match field {
        "early_start_date" => LevelKey::EarlyStart,
        "early_end_date" => LevelKey::EarlyFinish,
        "late_start_date" => LevelKey::LateStart,
        "late_end_date" => LevelKey::LateFinish,
        "total_float_hr_cnt" => LevelKey::TotalFloat,
        "task_code" => LevelKey::ActivityId,
        _ => return None,
    })
}

fn level_key_field(k: LevelKey) -> &'static str {
    match k {
        LevelKey::EarlyStart => "early_start_date",
        LevelKey::EarlyFinish => "early_end_date",
        LevelKey::LateStart => "late_start_date",
        LevelKey::LateFinish => "late_end_date",
        LevelKey::TotalFloat => "total_float_hr_cnt",
        LevelKey::ActivityId => "task_code",
    }
}

/// SCHEDOPTIONS.LevelPriorityList, e.g. `early_start_date,/ASC` entries
/// separated by DEL characters. Fields V6 has no equivalent for (such as
/// activity priority) are skipped.
fn parse_level_priority(code: &str) -> Vec<(LevelKey, bool)> {
    code.split('\u{7f}')
        .filter_map(|e| {
            let field = e.split(',').next()?.trim();
            let desc = e.rsplit('/').next()?.trim().eq_ignore_ascii_case("DESC");
            Some((level_key(field)?, desc))
        })
        .collect()
}

fn level_priority_code(list: &[(LevelKey, bool)]) -> String {
    let mut out = String::new();
    for &(k, desc) in list {
        out.push_str(level_key_field(k));
        out.push_str(if desc { ",/DESC" } else { ",/ASC" });
        out.push('\u{7f}');
    }
    out.push_str("\u{7f}\u{7f}");
    out
}

/// Leveling settings from SCHEDOPTIONS and RSRCLEVELLIST.
fn load_level(x: &XerFile, proj_id: u64, hpd: f64) -> LevelSettings {
    let mut l = LevelSettings::default();
    let Some(st) = x.table("SCHEDOPTIONS") else {
        return l;
    };
    let Some(r) = st
        .rows
        .iter()
        .find(|r| id(st.get(r, "proj_id")) == Some(proj_id))
    else {
        return l;
    };
    l.within_float = flag(st.get(r, "level_within_float_flag")).unwrap_or(false);
    l.preserve_min_float =
        (num(st.get(r, "level_float_thrs_cnt")).unwrap_or(0.0) / hpd).round() as i64;
    l.max_overallocation_pct = num(st.get(r, "level_over_alloc_pct")).unwrap_or(0.0);
    if let Some(c) = st.get(r, "LevelPriorityList") {
        l.priority = parse_level_priority(c);
    }
    if flag(st.get(r, "level_all_rsrc_flag")) == Some(false) {
        let so = id(st.get(r, "schedoptions_id"));
        l.resources = Some(
            x.table("RSRCLEVELLIST")
                .map(|t| {
                    t.rows
                        .iter()
                        .filter(|lr| id(t.get(lr, "schedoptions_id")) == so)
                        .filter_map(|lr| id(t.get(lr, "rsrc_id")))
                        .collect()
                })
                .unwrap_or_default(),
        );
    }
    l
}

/// Write leveling settings back, changing only values that differ.
fn store_level(x: &mut XerFile, s: &Schedule) {
    let l = &s.level;
    let hpd = s.default_calendar().hours_per_day;
    let Some(st) = x.table_mut("SCHEDOPTIONS") else {
        return;
    };
    let Some(i) = st
        .rows
        .iter()
        .position(|r| id(st.get(r, "proj_id")) == Some(s.project.id))
    else {
        return;
    };
    let get = |st: &Table, f: &str| st.get(&st.rows[i], f).map(str::to_owned);
    let so = get(st, "schedoptions_id");
    if flag(get(st, "level_within_float_flag").as_deref()).unwrap_or(false) != l.within_float {
        st.set(i, "level_within_float_flag", yn(l.within_float));
    }
    let old_min =
        (num(get(st, "level_float_thrs_cnt").as_deref()).unwrap_or(0.0) / hpd).round() as i64;
    if old_min != l.preserve_min_float {
        st.set(
            i,
            "level_float_thrs_cnt",
            hours(l.preserve_min_float as f64, hpd),
        );
    }
    let old_pct = num(get(st, "level_over_alloc_pct").as_deref()).unwrap_or(0.0);
    if (old_pct - l.max_overallocation_pct).abs() > 1e-9 {
        st.set(i, "level_over_alloc_pct", num_str(l.max_overallocation_pct));
    }
    let old_priority = get(st, "LevelPriorityList")
        .map(|c| parse_level_priority(&c))
        .unwrap_or_default();
    if old_priority != l.priority {
        st.set(i, "LevelPriorityList", level_priority_code(&l.priority));
    }
    let all = l.resources.is_none();
    if flag(get(st, "level_all_rsrc_flag").as_deref()).unwrap_or(true) != all {
        st.set(i, "level_all_rsrc_flag", yn(all));
    }
    let (Some(list), Some(so)) = (&l.resources, so) else {
        return;
    };
    if x.table("RSRCLEVELLIST").is_none() {
        x.tables.push(Table::new(
            "RSRCLEVELLIST",
            &["rsrc_level_list_id", "schedoptions_id", "rsrc_id"],
        ));
    }
    let Some(t) = x.table_mut("RSRCLEVELLIST") else {
        return;
    };
    let mine = |t: &Table, r: &[String]| t.get(r, "schedoptions_id") == Some(so.as_str());
    let mut old: Vec<u64> = t
        .rows
        .iter()
        .filter(|r| mine(t, r))
        .filter_map(|r| id(t.get(r, "rsrc_id")))
        .collect();
    let mut new = list.clone();
    old.sort_unstable();
    new.sort_unstable();
    new.dedup();
    if old == new {
        return;
    }
    let mut next_id = t
        .rows
        .iter()
        .filter_map(|r| id(t.get(r, "rsrc_level_list_id")))
        .max()
        .unwrap_or(0);
    let keep: Vec<Vec<String>> = t.rows.iter().filter(|r| !mine(t, r)).cloned().collect();
    t.rows = keep;
    for r in new {
        next_id += 1;
        let n = t.rows.len();
        t.rows.push(Vec::new());
        t.set(n, "rsrc_level_list_id", next_id.to_string());
        t.set(n, "schedoptions_id", so.clone());
        t.set(n, "rsrc_id", r.to_string());
    }
}

/// Schedule options from PROJECT and SCHEDOPTIONS.
fn load_options(
    x: &XerFile,
    pt: &Table,
    prow: &[String],
    proj_id: u64,
    hpd: f64,
) -> ScheduleOptions {
    let mut o = ScheduleOptions::default();
    let threshold = num(pt.get(prow, "critical_drtn_hr_cnt")).unwrap_or(0.0) / hpd;
    o.critical = match pt.get(prow, "critical_path_type") {
        Some(c) if longest_path(c) => CriticalBy::LongestPath,
        _ => CriticalBy::TotalFloat(threshold),
    };
    let Some(st) = x.table("SCHEDOPTIONS") else {
        return o;
    };
    let Some(r) = st
        .rows
        .iter()
        .find(|r| id(st.get(r, "proj_id")) == Some(proj_id))
        // A row for no project in particular covers them all.
        .or(st.rows.first().filter(|r| st.get(r, "proj_id").is_none()))
    else {
        return o;
    };
    o.progress = match (
        flag(st.get(r, "sched_retained_logic")),
        flag(st.get(r, "sched_progress_override")),
    ) {
        (Some(true), _) | (None, None) => ProgressLogic::RetainedLogic,
        (_, Some(true)) => ProgressLogic::ProgressOverride,
        _ => ProgressLogic::ActualDates,
    };
    if let Some(c) = st.get(r, "sched_float_type") {
        o.float = float_kind(c);
    }
    if let Some(c) = st.get(r, "sched_calendar_on_relationship_lag") {
        o.lag_calendar = lag_calendar(c);
    }
    if let Some(b) = flag(st.get(r, "sched_open_critical_flag")) {
        o.open_ended_critical = b;
    }
    if let Some(b) = flag(st.get(r, "sched_use_expect_end_flag")) {
        o.use_expected_finish = b;
    }
    if let Some(b) = flag(st.get(r, "sched_lag_early_start_flag")) {
        o.ss_lag_from_early_start = b;
    }
    let fp = &mut o.float_paths;
    if let Some(b) = flag(st.get(r, "enable_multiple_longest_path_calc")) {
        fp.enabled = b;
    }
    if let Some(b) = flag(st.get(r, "use_total_float_multiple_longest_paths")) {
        fp.by_total_float = b;
    }
    let limited = flag(st.get(r, "limit_multiple_longest_path_calc")).unwrap_or(true);
    if let Some(m) = num(st.get(r, "max_multiple_longest_path")) {
        fp.max_paths = m.clamp(0.0, 10_000.0) as u32;
    }
    if !limited {
        fp.max_paths = 0;
    }
    fp.end = id(st.get(r, "key_activity_for_multiple_longest_paths"));
    o.ignore_external = st
        .get(r, "sched_outer_depend_type")
        .is_some_and(ignores_other_projects);
    o
}

/// SCHEDOPTIONS.sched_outer_depend_type: P6 writes `SD_Both` to use
/// relationships to and from other projects and `SD_None` to ignore them.
fn ignores_other_projects(code: &str) -> bool {
    let c = code.to_ascii_lowercase();
    c.contains("none") || c.contains("ignore")
}

/// Write the schedule options back, changing only values that differ from
/// what the file already says.
fn store_options(x: &mut XerFile, s: &Schedule) {
    let o = s.options;
    let hpd = s.default_calendar().hours_per_day;
    if let Some(pt) = x.table_mut("PROJECT") {
        for i in 0..pt.rows.len() {
            if id(pt.get(&pt.rows[i], "proj_id")) != Some(s.project.id) {
                continue;
            }
            let was_longest = pt
                .get(&pt.rows[i], "critical_path_type")
                .is_some_and(longest_path);
            match o.critical {
                CriticalBy::LongestPath if !was_longest => {
                    pt.set(i, "critical_path_type", "CT_DrivPath".into())
                }
                CriticalBy::TotalFloat(limit) => {
                    if was_longest || pt.get(&pt.rows[i], "critical_path_type").is_none() {
                        pt.set(i, "critical_path_type", "CT_TotFloat".into());
                    }
                    let old = num(pt.get(&pt.rows[i], "critical_drtn_hr_cnt")).unwrap_or(0.0);
                    if (old / hpd - limit).abs() > 1e-6 {
                        pt.set(i, "critical_drtn_hr_cnt", hours(limit, hpd));
                    }
                }
                _ => {}
            }
            let old_mfb = finish_date(pt.get(&pt.rows[i], "plan_end_date"));
            if old_mfb != s.project.must_finish_by {
                pt.set(
                    i,
                    "plan_end_date",
                    s.project.must_finish_by.map(fmt_finish).unwrap_or_default(),
                );
            }
        }
    }
    if x.table("SCHEDOPTIONS").is_none() {
        let mut t = Table::new("SCHEDOPTIONS", &["schedoptions_id", "proj_id"]);
        t.rows.push(vec!["1".into(), s.project.id.to_string()]);
        x.tables.push(t);
    }
    let Some(st) = x.table_mut("SCHEDOPTIONS") else {
        return;
    };
    let Some(i) = st
        .rows
        .iter()
        .position(|r| id(st.get(r, "proj_id")) == Some(s.project.id))
    else {
        return;
    };
    let get = |st: &Table, f: &str| st.get(&st.rows[i], f).map(str::to_owned);
    let (retained, overridden) = match o.progress {
        ProgressLogic::RetainedLogic => (true, false),
        ProgressLogic::ProgressOverride => (false, true),
        ProgressLogic::ActualDates => (false, false),
    };
    for (field, value) in [
        ("sched_retained_logic", retained),
        ("sched_progress_override", overridden),
        ("sched_open_critical_flag", o.open_ended_critical),
        ("sched_use_expect_end_flag", o.use_expected_finish),
        ("sched_lag_early_start_flag", o.ss_lag_from_early_start),
    ] {
        if flag(get(st, field).as_deref()) != Some(value) {
            st.set(i, field, yn(value));
        }
    }
    let fp = o.float_paths;
    for (field, value) in [
        ("enable_multiple_longest_path_calc", fp.enabled),
        ("use_total_float_multiple_longest_paths", fp.by_total_float),
        ("limit_multiple_longest_path_calc", fp.max_paths > 0),
    ] {
        let was = flag(get(st, field).as_deref());
        // Unset fields stay unset while they hold P6's default.
        let default = field != "enable_multiple_longest_path_calc";
        if was != Some(value) && !(was.is_none() && value == default) {
            st.set(i, field, yn(value));
        }
    }
    if fp.max_paths > 0
        && num(get(st, "max_multiple_longest_path").as_deref()) != Some(fp.max_paths as f64)
        && !(fp.max_paths == 10 && get(st, "max_multiple_longest_path").is_none())
    {
        st.set(i, "max_multiple_longest_path", fp.max_paths.to_string());
    }
    if id(get(st, "key_activity_for_multiple_longest_paths").as_deref()) != fp.end {
        st.set(
            i,
            "key_activity_for_multiple_longest_paths",
            fp.end.map(|e| e.to_string()).unwrap_or_default(),
        );
    }
    if get(st, "sched_outer_depend_type").is_some_and(|c| ignores_other_projects(&c))
        != o.ignore_external
    {
        st.set(
            i,
            "sched_outer_depend_type",
            if o.ignore_external {
                "SD_None"
            } else {
                "SD_Both"
            }
            .into(),
        );
    }
    if get(st, "sched_float_type").map(|c| float_kind(&c)) != Some(o.float) {
        st.set(i, "sched_float_type", float_code(o.float).into());
    }
    if get(st, "sched_calendar_on_relationship_lag").map(|c| lag_calendar(&c))
        != Some(o.lag_calendar)
    {
        st.set(
            i,
            "sched_calendar_on_relationship_lag",
            lag_calendar_code(o.lag_calendar).into(),
        );
    }
}

/// Build a V6 schedule from an XER file. When the file holds several
/// projects, the one with the most activities is loaded.
pub fn load_schedule(x: &XerFile) -> Result<Schedule, XerError> {
    let pt = x
        .table("PROJECT")
        .ok_or(XerError::MissingTable("PROJECT"))?;
    let tt = x.table("TASK").ok_or(XerError::MissingTable("TASK"))?;

    let mut task_count: HashMap<u64, usize> = HashMap::new();
    for r in &tt.rows {
        if let Some(p) = id(tt.get(r, "proj_id")) {
            *task_count.entry(p).or_default() += 1;
        }
    }
    let prow = pt
        .rows
        .iter()
        .max_by_key(|r| {
            id(pt.get(r, "proj_id"))
                .and_then(|p| task_count.get(&p).copied())
                .unwrap_or(0)
        })
        .ok_or(XerError::NoProject)?;
    let proj_id = id(pt.get(prow, "proj_id")).ok_or(XerError::NoProject)?;
    load_project(x, proj_id)
}

/// The projects in an XER file: id, short name and number of activities.
pub fn project_list(x: &XerFile) -> Vec<(u64, String, usize)> {
    let (Some(pt), Some(tt)) = (x.table("PROJECT"), x.table("TASK")) else {
        return Vec::new();
    };
    let mut count: HashMap<u64, usize> = HashMap::new();
    for t in &tt.rows {
        if let Some(p) = id(tt.get(t, "proj_id")) {
            *count.entry(p).or_default() += 1;
        }
    }
    pt.rows
        .iter()
        .filter_map(|r| {
            let p = id(pt.get(r, "proj_id"))?;
            let n = count.get(&p).copied().unwrap_or(0);
            Some((p, pt.get(r, "proj_short_name").unwrap_or("").to_string(), n))
        })
        .collect()
}

/// Build a V6 schedule for one project in an XER file.
pub fn load_project(x: &XerFile, proj_id: u64) -> Result<Schedule, XerError> {
    let pt = x
        .table("PROJECT")
        .ok_or(XerError::MissingTable("PROJECT"))?;
    let tt = x.table("TASK").ok_or(XerError::MissingTable("TASK"))?;
    let prow = pt
        .rows
        .iter()
        .find(|r| id(pt.get(r, "proj_id")) == Some(proj_id))
        .ok_or(XerError::NoProject)?;
    let data_date = start_date(pt.get(prow, "last_recalc_date"))
        .or_else(|| start_date(pt.get(prow, "plan_start_date")))
        .unwrap_or_else(|| chrono::Local::now().date_naive());

    // Calendars.
    let mut calendars = Vec::new();
    if let Some(ct) = x.table("CALENDAR") {
        for r in &ct.rows {
            let Some(cid) = id(ct.get(r, "clndr_id")) else {
                continue;
            };
            let mut c = Calendar::standard(cid);
            c.name = ct.get(r, "clndr_name").unwrap_or("Calendar").into();
            if let Some(h) = num(ct.get(r, "day_hr_cnt")).filter(|&h| h > 0.0) {
                c.hours_per_day = h;
            }
            if let Some(data) = ct.get(r, "clndr_data") {
                apply_clndr_data(&mut c, data);
            }
            calendars.push(c);
        }
    }
    let default_calendar = id(pt.get(prow, "clndr_id")).or_else(|| {
        let ct = x.table("CALENDAR")?;
        ct.rows
            .iter()
            .find(|r| ct.get(r, "default_flag") == Some("Y"))
            .and_then(|r| id(ct.get(r, "clndr_id")))
    });
    if calendars.is_empty() {
        calendars.push(Calendar::standard(0));
    }
    let hpd: HashMap<u64, f64> = calendars.iter().map(|c| (c.id, c.hours_per_day)).collect();
    let default_hpd = default_calendar
        .and_then(|c| hpd.get(&c).copied())
        .unwrap_or(8.0);

    let project = Project {
        id: proj_id,
        code: pt.get(prow, "proj_short_name").unwrap_or("").into(),
        name: pt.get(prow, "proj_short_name").unwrap_or("Project").into(),
        data_date,
        default_calendar,
        must_finish_by: finish_date(pt.get(prow, "plan_end_date")),
    };
    let mut s = Schedule::new(project);
    s.calendars = calendars;
    s.options = load_options(x, pt, prow, proj_id, default_hpd);
    s.level = load_level(x, proj_id, default_hpd);

    // WBS.
    if let Some(wt) = x.table("PROJWBS") {
        for r in &wt.rows {
            if id(wt.get(r, "proj_id")) != Some(proj_id) {
                continue;
            }
            let Some(wid) = id(wt.get(r, "wbs_id")) else {
                continue;
            };
            if wt.get(r, "proj_node_flag") == Some("Y") {
                // The project's own root node: use its name for the project.
                if let Some(n) = wt.get(r, "wbs_name") {
                    s.project.name = n.into();
                }
            }
            s.wbs.push(Wbs {
                id: wid,
                parent: id(wt.get(r, "parent_wbs_id")),
                code: wt.get(r, "wbs_short_name").unwrap_or("").into(),
                name: wt.get(r, "wbs_name").unwrap_or("").into(),
                seq: num(wt.get(r, "seq_num")).unwrap_or(0.0) as i64,
            });
        }
    }

    // Activities.
    let mut exact_durations = Vec::new();
    for r in &tt.rows {
        if id(tt.get(r, "proj_id")) != Some(proj_id) {
            continue;
        }
        let Some(tid) = id(tt.get(r, "task_id")) else {
            continue;
        };
        let cal = id(tt.get(r, "clndr_id"));
        let h = cal
            .and_then(|c| hpd.get(&c).copied())
            .unwrap_or(default_hpd);
        let days = |field: &str| {
            num(tt.get(r, field)).map(|v| ((v / h).round() as i64).clamp(0, MAX_WORK_DAYS))
        };
        // Part-day durations are kept in hours too.
        let part_day = |v: f64| (v / h - (v / h).round()).abs() > 1e-6;
        let orig_h = num(tt.get(r, "target_drtn_hr_cnt")).filter(|v| *v >= 0.0);
        let rem_h = num(tt.get(r, "remain_drtn_hr_cnt")).filter(|v| *v >= 0.0);
        if orig_h.is_some_and(part_day) || rem_h.is_some_and(part_day) {
            let o = orig_h.unwrap_or(0.0);
            exact_durations.push((tid, (o, rem_h.unwrap_or(o))));
        }
        let mut a = Activity::new(
            tid,
            tt.get(r, "task_code").unwrap_or(""),
            tt.get(r, "task_name").unwrap_or(""),
            0,
        );
        a.wbs = id(tt.get(r, "wbs_id"));
        a.calendar = cal;
        a.kind = match tt.get(r, "task_type").unwrap_or("TT_Task") {
            "TT_Mile" => ActivityKind::StartMilestone,
            "TT_FinMile" => ActivityKind::FinishMilestone,
            "TT_LOE" => ActivityKind::LevelOfEffort,
            "TT_WBS" => ActivityKind::WbsSummary,
            "TT_Rsrc" => ActivityKind::ResourceDependent,
            _ => ActivityKind::Task,
        };
        a.status = match tt.get(r, "status_code").unwrap_or("TK_NotStart") {
            "TK_Active" => Status::InProgress,
            "TK_Complete" => Status::Completed,
            _ => Status::NotStarted,
        };
        a.duration_days = days("target_drtn_hr_cnt").unwrap_or(0);
        a.remaining_days = days("remain_drtn_hr_cnt").unwrap_or(a.duration_days);
        a.actual_start = start_date(tt.get(r, "act_start_date"));
        a.actual_finish = finish_date(tt.get(r, "act_end_date"));
        a.expected_finish = finish_date(tt.get(r, "expect_end_date"));
        a.suspend = start_date(tt.get(r, "suspend_date"));
        a.resume = start_date(tt.get(r, "resume_date"));
        for (k, d) in [("cstr_type", "cstr_date"), ("cstr_type2", "cstr_date2")] {
            if let Some(c) = read_constraint(tt.get(r, k), tt.get(r, d)) {
                a.constraints.push(c);
            }
        }
        let reference = ReferenceDates {
            early_start: start_date(tt.get(r, "early_start_date")),
            early_finish: finish_date(tt.get(r, "early_end_date")),
            late_start: start_date(tt.get(r, "late_start_date")),
            late_finish: finish_date(tt.get(r, "late_end_date")),
            total_float_days: num(tt.get(r, "total_float_hr_cnt")).map(|v| v / h),
            free_float_days: num(tt.get(r, "free_float_hr_cnt")).map(|v| v / h),
        };
        if reference != ReferenceDates::default() {
            a.reference = Some(reference);
        }
        let external = ExternalDates {
            early_start: start_date(tt.get(r, "external_early_start_date")),
            late_finish: finish_date(tt.get(r, "external_late_end_date")),
        };
        if external != ExternalDates::default() {
            s.external.insert(tid, external);
        }
        s.activities.push(a);
    }
    s.hours.durations.extend(exact_durations);

    // Relationships.
    if let Some(rt) = x.table("TASKPRED") {
        // Calendar of each activity, which also tells which ones are known.
        let cal_of: HashMap<u64, Option<u64>> =
            s.activities.iter().map(|a| (a.id, a.calendar)).collect();
        for r in &rt.rows {
            let (Some(succ), Some(pred)) =
                (id(rt.get(r, "task_id")), id(rt.get(r, "pred_task_id")))
            else {
                continue;
            };
            if !cal_of.contains_key(&succ) || !cal_of.contains_key(&pred) {
                continue; // Links to other projects are outside this schedule.
            }
            let kind = match rt.get(r, "pred_type").unwrap_or("PR_FS") {
                "PR_SS" => RelType::StartToStart,
                "PR_FF" => RelType::FinishToFinish,
                "PR_SF" => RelType::StartToFinish,
                _ => RelType::FinishToStart,
            };
            let h = cal_of
                .get(&succ)
                .copied()
                .flatten()
                .and_then(|c| hpd.get(&c).copied())
                .unwrap_or(default_hpd);
            let lag_h = num(rt.get(r, "lag_hr_cnt"));
            let lag_days = lag_h
                .map(|v| ((v / h).round() as i64).clamp(-MAX_WORK_DAYS, MAX_WORK_DAYS))
                .unwrap_or(0);
            if let Some(v) = lag_h.filter(|v| (v / h - (v / h).round()).abs() > 1e-6) {
                s.hours.lags.insert((pred, succ, kind), v);
            }
            s.relationships.push(Relationship {
                predecessor: pred,
                successor: succ,
                kind,
                lag_days,
            });
        }
    }
    load_resources(x, &mut s, &hpd, default_hpd);
    load_codes(x, &mut s);
    load_external(x, &mut s, &hpd, default_hpd);
    Ok(s)
}

/// Links to and from activities in other projects. Where P6 stored no
/// external dates for an activity but the other project is in the file, the
/// dates are worked out from the dates P6 last gave the other activity.
fn load_external(x: &XerFile, s: &mut Schedule, hpd: &HashMap<u64, f64>, default_hpd: f64) {
    let (Some(rt), Some(tt)) = (x.table("TASKPRED"), x.table("TASK")) else {
        return;
    };
    let ours: HashMap<u64, usize> = s
        .activities
        .iter()
        .enumerate()
        .map(|(i, a)| (a.id, i))
        .collect();
    let mut links = Vec::new();
    for r in &rt.rows {
        let (Some(succ), Some(pred)) = (id(rt.get(r, "task_id")), id(rt.get(r, "pred_task_id")))
        else {
            continue;
        };
        let (mine, other, from_other) = match (ours.get(&succ), ours.get(&pred)) {
            (Some(&i), None) => (i, pred, true),
            (None, Some(&i)) => (i, succ, false),
            _ => continue,
        };
        let kind = match rt.get(r, "pred_type").unwrap_or("PR_FS") {
            "PR_SS" => RelType::StartToStart,
            "PR_FF" => RelType::FinishToFinish,
            "PR_SF" => RelType::StartToFinish,
            _ => RelType::FinishToStart,
        };
        let a = &s.activities[mine];
        let h = a
            .calendar
            .and_then(|c| hpd.get(&c).copied())
            .unwrap_or(default_hpd);
        let lag_days = num(rt.get(r, "lag_hr_cnt"))
            .map(|v| ((v / h).round() as i64).clamp(-MAX_WORK_DAYS, MAX_WORK_DAYS))
            .unwrap_or(0);
        links.push((mine, other, from_other, kind, lag_days));
    }
    if links.is_empty() {
        return;
    }
    let wanted: HashSet<u64> = links.iter().map(|l| l.1).collect();
    let others: HashMap<u64, &Vec<String>> = tt
        .rows
        .iter()
        .filter_map(|r| id(tt.get(r, "task_id")).map(|t| (t, r)))
        .filter(|(t, _)| wanted.contains(t))
        .collect();
    let project_names: HashMap<u64, String> = x
        .table("PROJECT")
        .map(|pt| {
            pt.rows
                .iter()
                .filter_map(|r| {
                    Some((
                        id(pt.get(r, "proj_id"))?,
                        pt.get(r, "proj_short_name").unwrap_or("").to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let stored: HashSet<u64> = s.external.keys().copied().collect();
    let mut derived: HashMap<u64, ExternalDates> = HashMap::new();
    for &(mine, other, from_other, kind, lag) in &links {
        let a = &s.activities[mine];
        let row = others.get(&other);
        let get = |f: &str| row.and_then(|r| tt.get(r, f));
        s.external_links.push(ExternalLink {
            activity: a.id,
            other_project: id(get("proj_id"))
                .and_then(|p| project_names.get(&p).cloned())
                .unwrap_or_default(),
            other_code: get("task_code").unwrap_or("").into(),
            other_name: get("task_name").unwrap_or("").into(),
            from_other,
            kind,
            lag_days: lag,
        });
        if row.is_none() || stored.contains(&a.id) || a.status == Status::Completed {
            continue;
        }
        let done = get("status_code") == Some("TK_Complete");
        let started = start_date(get("act_start_date"));
        let finished = finish_date(get("act_end_date"));
        let cal = s.calendar_for(a);
        let d = match a.status {
            Status::InProgress => a.remaining_days,
            _ => a.duration_days,
        }
        .max(0);
        let e = derived.entry(a.id).or_default();
        if from_other {
            let Some(ps) = started.or(start_date(get("early_start_date"))) else {
                continue;
            };
            let pf = finished
                .or(finish_date(get("early_end_date")))
                .unwrap_or(ps);
            let after = |t: NaiveDate| cal.snap_start(cal.add_work_days(cal.snap_start(t), lag));
            // Earliest start, or for finish links the earliest finish.
            let es = match kind {
                RelType::FinishToStart => after(next(pf)),
                RelType::StartToStart => after(ps),
                RelType::FinishToFinish | RelType::StartToFinish => {
                    let t = if kind == RelType::FinishToFinish {
                        next(pf)
                    } else {
                        ps
                    };
                    let finish = cal.add_work_days(cal.snap_start(t), lag);
                    cal.snap_start(cal.add_work_days(finish, -d))
                }
            };
            e.early_start = Some(e.early_start.map_or(es, |x| x.max(es)));
        } else {
            if done {
                continue;
            }
            let Some(ls) = start_date(get("late_start_date")) else {
                continue;
            };
            let lf = finish_date(get("late_end_date")).unwrap_or(ls);
            let before = |t: NaiveDate| cal.add_work_days(t, -lag);
            // Latest (exclusive) finish.
            let fe = match kind {
                RelType::FinishToStart => before(ls),
                RelType::FinishToFinish => before(next(lf)),
                RelType::StartToStart | RelType::StartToFinish => {
                    if started.is_some() {
                        continue;
                    }
                    let t = if kind == RelType::StartToStart {
                        ls
                    } else {
                        next(lf)
                    };
                    cal.add_work_days(before(t), d)
                }
            };
            let lf = cal.last_work_day(fe);
            e.late_finish = Some(e.late_finish.map_or(lf, |x| x.min(lf)));
        }
    }
    for (k, e) in derived {
        if e != ExternalDates::default() {
            s.external.insert(k, e);
        }
    }
}

/// ACTVTYPE, ACTVCODE and TASKACTV: activity code types (global ones and
/// this project's), their values, and each activity's values.
fn load_codes(x: &XerFile, s: &mut Schedule) {
    let (Some(tt), Some(ct)) = (x.table("ACTVTYPE"), x.table("ACTVCODE")) else {
        return;
    };
    let proj = s.project.id;
    for r in &tt.rows {
        let Some(tid) = id(tt.get(r, "actv_code_type_id")) else {
            continue;
        };
        if id(tt.get(r, "proj_id")).is_some_and(|p| p != proj) {
            continue; // another project's codes
        }
        s.code_types.push(CodeType {
            id: tid,
            name: tt.get(r, "actv_code_type").unwrap_or("Code").into(),
            seq: num(tt.get(r, "seq_num")).unwrap_or(0.0) as i64,
        });
    }
    let types: HashSet<u64> = s.code_types.iter().map(|t| t.id).collect();
    for r in &ct.rows {
        let (Some(vid), Some(tid)) = (
            id(ct.get(r, "actv_code_id")),
            id(ct.get(r, "actv_code_type_id")),
        ) else {
            continue;
        };
        if !types.contains(&tid) {
            continue;
        }
        s.code_values.push(CodeValue {
            id: vid,
            code_type: tid,
            short_name: ct.get(r, "short_name").unwrap_or("").into(),
            name: ct.get(r, "actv_code_name").unwrap_or("").into(),
            seq: num(ct.get(r, "seq_num")).unwrap_or(0.0) as i64,
        });
    }
    s.code_types.sort_by_key(|t| (t.seq, t.id));
    s.code_values.sort_by_key(|v| (v.code_type, v.seq, v.id));
    let values: HashMap<u64, u64> = s.code_values.iter().map(|v| (v.id, v.code_type)).collect();
    let Some(ta) = x.table("TASKACTV") else {
        return;
    };
    let index: HashMap<u64, usize> = s
        .activities
        .iter()
        .enumerate()
        .map(|(i, a)| (a.id, i))
        .collect();
    for r in &ta.rows {
        let (Some(task), Some(vid)) = (id(ta.get(r, "task_id")), id(ta.get(r, "actv_code_id")))
        else {
            continue;
        };
        if let (Some(&i), Some(&tid)) = (index.get(&task), values.get(&vid)) {
            s.activities[i].codes.insert(tid, vid);
        }
    }
}

/// Make TASKACTV match the activities' code values (this project's
/// activities only; rows for code types V6 didn't load are kept).
fn write_codes(x: &mut XerFile, s: &Schedule) {
    let want: Vec<(u64, u64, u64)> = s
        .activities
        .iter()
        .flat_map(|a| a.codes.iter().map(move |(&t, &v)| (a.id, t, v)))
        .collect();
    if x.table("TASKACTV").is_none() {
        if want.is_empty() {
            return;
        }
        x.tables.push(Table::new(
            "TASKACTV",
            &["task_id", "actv_code_type_id", "actv_code_id", "proj_id"],
        ));
    }
    let ours: HashSet<u64> = s.activities.iter().map(|a| a.id).collect();
    let types: HashSet<u64> = s.code_types.iter().map(|t| t.id).collect();
    let mut want_set: HashMap<(u64, u64), u64> =
        want.iter().map(|&(a, t, v)| ((a, t), v)).collect();
    let ta = x.table_mut("TASKACTV").expect("added above");
    let mut keep = Vec::with_capacity(ta.rows.len());
    for r in std::mem::take(&mut ta.rows) {
        let task = id(ta.get(&r, "task_id"));
        let tid = id(ta.get(&r, "actv_code_type_id"));
        let vid = id(ta.get(&r, "actv_code_id"));
        match (task, tid, vid) {
            (Some(a), Some(t), Some(v)) if ours.contains(&a) && types.contains(&t) => {
                // Keep the row only if it is still wanted, unchanged.
                if want_set.get(&(a, t)) == Some(&v) {
                    want_set.remove(&(a, t));
                    keep.push(r);
                }
            }
            _ => keep.push(r),
        }
    }
    ta.rows = keep;
    for &(a, t, v) in &want {
        if want_set.remove(&(a, t)).is_some() {
            let i = ta.rows.len();
            ta.rows.push(vec![String::new(); ta.fields.len()]);
            ta.set(i, "task_id", a.to_string());
            ta.set(i, "actv_code_type_id", t.to_string());
            ta.set(i, "actv_code_id", v.to_string());
            ta.set(i, "proj_id", s.project.id.to_string());
        }
    }
}

fn resource_kind_code(k: ResourceKind) -> &'static str {
    match k {
        ResourceKind::Labor => "RT_Labor",
        ResourceKind::Nonlabor => "RT_Equip",
        ResourceKind::Material => "RT_Mat",
    }
}

fn num_str(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// RSRC, RSRCRATE and TASKRSRC. V6 counts resources in units at work at the
/// same time, which is P6's quantity per hour (1 = one full-time person).
fn load_resources(x: &XerFile, s: &mut Schedule, hpd: &HashMap<u64, f64>, default_hpd: f64) {
    let Some(rt) = x.table("RSRC") else { return };
    let data_date = s.project.data_date;

    // Latest limit in effect at the data date (else the earliest one).
    let mut rates: HashMap<u64, Vec<(NaiveDate, f64)>> = HashMap::new();
    if let Some(rr) = x.table("RSRCRATE") {
        for r in &rr.rows {
            let (Some(rid), Some(max)) =
                (id(rr.get(r, "rsrc_id")), num(rr.get(r, "max_qty_per_hr")))
            else {
                continue;
            };
            let from = start_date(rr.get(r, "start_date")).unwrap_or(NaiveDate::MIN);
            rates.entry(rid).or_default().push((from, max));
        }
    }
    let limits: HashMap<u64, f64> = rates
        .into_iter()
        .filter_map(|(rid, mut v)| {
            v.sort_by_key(|e| e.0);
            let chosen = v.iter().rev().find(|e| e.0 <= data_date).or(v.first())?;
            Some((rid, chosen.1))
        })
        .collect();

    for r in &rt.rows {
        let Some(rid) = id(rt.get(r, "rsrc_id")) else {
            continue;
        };
        let kind = match rt.get(r, "rsrc_type").unwrap_or("RT_Labor") {
            "RT_Equip" => ResourceKind::Nonlabor,
            "RT_Mat" => ResourceKind::Material,
            _ => ResourceKind::Labor,
        };
        let max = limits
            .get(&rid)
            .copied()
            .or_else(|| num(rt.get(r, "max_qty_per_hr")));
        s.resources.push(Resource {
            id: rid,
            code: rt.get(r, "rsrc_short_name").unwrap_or("").into(),
            name: rt.get(r, "rsrc_name").unwrap_or("").into(),
            kind,
            max_units_per_day: max.filter(|&m| m > 0.0),
            calendar: id(rt.get(r, "clndr_id")),
        });
    }

    let Some(tr) = x.table("TASKRSRC") else {
        return;
    };
    let known: std::collections::HashSet<u64> = s.resources.iter().map(|r| r.id).collect();
    // (calendar, original duration) of each activity.
    let acts: HashMap<u64, (Option<u64>, i64)> = s
        .activities
        .iter()
        .map(|a| (a.id, (a.calendar, a.duration_days)))
        .collect();
    for r in &tr.rows {
        let (Some(task), Some(rid)) = (id(tr.get(r, "task_id")), id(tr.get(r, "rsrc_id"))) else {
            continue;
        };
        let Some(&(calendar, duration_days)) = acts.get(&task) else {
            continue;
        };
        if !known.contains(&rid) {
            continue;
        }
        let units = num(tr.get(r, "remain_qty_per_hr"))
            .filter(|&u| u > 0.0)
            .or_else(|| num(tr.get(r, "target_qty_per_hr")))
            .filter(|&u| u > 0.0)
            .or_else(|| {
                // Fall back to total quantity spread over the duration.
                let h = calendar
                    .and_then(|c| hpd.get(&c).copied())
                    .unwrap_or(default_hpd);
                let qty = num(tr.get(r, "target_qty"))?;
                (duration_days > 0).then(|| qty / (duration_days as f64 * h))
            })
            .unwrap_or(0.0);
        s.assignments.push(Assignment {
            activity: task,
            resource: rid,
            units_per_day: units,
        });
    }
}

/// Hours per working day of each activity's calendar.
fn hours_per_day_map(s: &Schedule) -> HashMap<u64, f64> {
    s.activities
        .iter()
        .map(|a| (a.id, s.calendar_for(a).hours_per_day))
        .collect()
}

fn fmt_start(d: NaiveDate) -> String {
    format!("{} 08:00", d.format("%Y-%m-%d"))
}

fn fmt_finish(d: NaiveDate) -> String {
    format!("{} 17:00", d.format("%Y-%m-%d"))
}

fn hours(days: f64, hpd: f64) -> String {
    let h = days * hpd;
    if h.fract() == 0.0 {
        format!("{h:.0}")
    } else {
        format!("{h}")
    }
}

/// The next free id in `table.field` (one more than the largest in use).
pub fn next_id(x: &XerFile, table: &str, field: &str) -> u64 {
    x.table(table)
        .map(|t| {
            t.rows
                .iter()
                .filter_map(|r| id(t.get(r, field)))
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0)
        + 1
}

/// Tables whose rows belong to one activity through `task_id`.
const TASK_CHILD_TABLES: &[&str] = &[
    "TASKRSRC", "TASKACTV", "TASKMEMO", "TASKPROC", "TASKDOC", "TASKFIN", "TASKNOTE", "PROJCOST",
];

/// Make the TASK and TASKPRED tables match the schedule: add rows for new
/// activities and relationships, delete rows (and their dependent rows) for
/// ones removed in V6, and update codes, WBS, types and lags.
fn sync_structure(x: &mut XerFile, s: &Schedule) {
    let proj = s.project.id;
    let ours: HashSet<u64> = s.activities.iter().map(|a| a.id).collect();
    let cal_default = s
        .project
        .default_calendar
        .or(s.calendars.first().map(|c| c.id))
        .unwrap_or(0);

    // Activities removed in V6.
    let mut removed: HashSet<u64> = HashSet::new();
    let mut existing: HashSet<u64> = HashSet::new();
    if let Some(tt) = x.table_mut("TASK") {
        let mut keep = Vec::with_capacity(tt.rows.len());
        for r in std::mem::take(&mut tt.rows) {
            let tid = id(tt.get(&r, "task_id"));
            if id(tt.get(&r, "proj_id")) == Some(proj)
                && let Some(t) = tid
                && !ours.contains(&t)
            {
                removed.insert(t);
                continue;
            }
            if let Some(t) = tid {
                existing.insert(t);
            }
            keep.push(r);
        }
        tt.rows = keep;
    }
    if !removed.is_empty() {
        let gone = |t: &Table, r: &[String], f: &str| {
            id(t.get(r, f)).is_some_and(|v| removed.contains(&v))
        };
        for name in TASK_CHILD_TABLES {
            if let Some(t) = x.table_mut(name) {
                let rows = std::mem::take(&mut t.rows);
                t.rows = rows
                    .into_iter()
                    .filter(|r| !gone(t, r, "task_id"))
                    .collect();
            }
        }
        if let Some(t) = x.table_mut("TASKPRED") {
            let rows = std::mem::take(&mut t.rows);
            t.rows = rows
                .into_iter()
                .filter(|r| !gone(t, r, "task_id") && !gone(t, r, "pred_task_id"))
                .collect();
        }
        // User-defined field values attached to tasks.
        let task_udfs: HashSet<u64> = x
            .table("UDFTYPE")
            .map(|t| {
                t.rows
                    .iter()
                    .filter(|r| t.get(r, "table_name") == Some("TASK"))
                    .filter_map(|r| id(t.get(r, "udf_type_id")))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(t) = x.table_mut("UDFVALUE") {
            let rows = std::mem::take(&mut t.rows);
            t.rows = rows
                .into_iter()
                .filter(|r| {
                    !(id(t.get(r, "udf_type_id")).is_some_and(|u| task_udfs.contains(&u))
                        && gone(t, r, "fk_id"))
                })
                .collect();
        }
    }

    // New activities: copy the settings of an existing activity of this
    // project (so P6 gets the fields it expects) and fill in V6's values.
    if let Some(tt) = x.table_mut("TASK") {
        let template = tt
            .rows
            .iter()
            .find(|r| id(tt.get(r, "proj_id")) == Some(proj))
            .cloned();
        const KEEP: &[&str] = &[
            "rev_fdbk_flag",
            "est_wt",
            "lock_plan_flag",
            "auto_compute_act_flag",
            "complete_pct_type",
            "duration_type",
            "priority_type",
            "float_path",
        ];
        for a in s.activities.iter().filter(|a| !existing.contains(&a.id)) {
            let mut row = vec![String::new(); tt.fields.len()];
            if let Some(t) = &template {
                for f in KEEP {
                    if let Some(c) = tt.col(f) {
                        row[c] = t[c].clone();
                    }
                }
            }
            tt.rows.push(row);
            let i = tt.rows.len() - 1;
            tt.set(i, "task_id", a.id.to_string());
            tt.set(i, "proj_id", proj.to_string());
            tt.set(i, "clndr_id", a.calendar.unwrap_or(cal_default).to_string());
            tt.set(i, "phys_complete_pct", "0".into());
            tt.set(i, "status_code", status_code(a.status).into());
            tt.set(i, "remain_drtn_hr_cnt", num_str(s.duration_hours(a).1));
            for (f, v) in [
                ("rev_fdbk_flag", "N"),
                ("lock_plan_flag", "N"),
                ("auto_compute_act_flag", "Y"),
                ("complete_pct_type", "CP_Drtn"),
                ("duration_type", "DT_FixedDUR2"),
                ("priority_type", "PT_Normal"),
            ] {
                if tt.col(f).is_some_and(|c| tt.rows[i][c].is_empty()) {
                    tt.set(i, f, v.into());
                }
            }
        }
    }

    // Relationships between this project's activities.
    if x.table("TASKPRED").is_none() && !s.relationships.is_empty() {
        x.tables.push(Table::new(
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
        ));
    }
    let mut next = next_id(x, "TASKPRED", "task_pred_id");
    let hours_per_day = hours_per_day_map(s);
    let hpd_of = |succ: u64| hours_per_day.get(&succ).copied().unwrap_or(8.0);
    let mut want: HashMap<(u64, u64), &Relationship> = HashMap::new();
    for r in &s.relationships {
        want.entry((r.predecessor, r.successor)).or_insert(r);
    }
    let Some(t) = x.table_mut("TASKPRED") else {
        return;
    };
    let mut seen: HashSet<(u64, u64)> = HashSet::new();
    let rows = std::mem::take(&mut t.rows);
    for r in rows {
        let pair = (id(t.get(&r, "pred_task_id")), id(t.get(&r, "task_id")));
        if let (Some(p), Some(q)) = pair
            && ours.contains(&p)
            && ours.contains(&q)
        {
            match want.get(&(p, q)) {
                Some(rel) if seen.insert((p, q)) => {
                    t.rows.push(r);
                    let i = t.rows.len() - 1;
                    let old_type = t.get(&t.rows[i], "pred_type").unwrap_or("").to_string();
                    if old_type != rel_code(rel.kind) {
                        t.set(i, "pred_type", rel_code(rel.kind).into());
                    }
                    let h = hpd_of(q);
                    let old_lag = num(t.get(&t.rows[i], "lag_hr_cnt")).unwrap_or(0.0);
                    if (old_lag / h).round() as i64 != rel.lag_days {
                        t.set(i, "lag_hr_cnt", hours(rel.lag_days as f64, h));
                    }
                }
                _ => {} // Deleted in V6 (or a duplicate).
            }
            continue;
        }
        t.rows.push(r);
    }
    for rel in &s.relationships {
        let key = (rel.predecessor, rel.successor);
        if !seen.insert(key) {
            continue;
        }
        t.rows.push(vec![String::new(); t.fields.len()]);
        let i = t.rows.len() - 1;
        t.set(i, "task_pred_id", next.to_string());
        next += 1;
        t.set(i, "task_id", rel.successor.to_string());
        t.set(i, "pred_task_id", rel.predecessor.to_string());
        t.set(i, "proj_id", proj.to_string());
        t.set(i, "pred_proj_id", proj.to_string());
        t.set(i, "pred_type", rel_code(rel.kind).into());
        t.set(
            i,
            "lag_hr_cnt",
            hours(rel.lag_days as f64, hpd_of(rel.successor)),
        );
    }
}

/// Write V6's edits (including added or deleted activities and
/// relationships) and schedule options into `x`, without calculated dates.
pub fn update_xer_structure(x: &mut XerFile, s: &Schedule) {
    store_options(x, s);
    store_level(x, s);
    sync_structure(x, s);
    write_task_fields(x, s);
    write_calendars(x, s);
    write_codes(x, s);
}

/// Write edited calendars back (work week, hours per day, exceptions).
/// Calendars that did not change keep P6's exact data, including its
/// hour-by-hour work times.
fn write_calendars(x: &mut XerFile, s: &Schedule) {
    let Some(ct) = x.table_mut("CALENDAR") else {
        return;
    };
    for i in 0..ct.rows.len() {
        let row = &ct.rows[i];
        let Some(cal) =
            id(ct.get(row, "clndr_id")).and_then(|c| s.calendars.iter().find(|k| k.id == c))
        else {
            continue;
        };
        let mut old = Calendar::standard(cal.id);
        old.name = ct.get(row, "clndr_name").unwrap_or("Calendar").into();
        if let Some(h) = num(ct.get(row, "day_hr_cnt")).filter(|&h| h > 0.0) {
            old.hours_per_day = h;
        }
        if let Some(data) = ct.get(row, "clndr_data") {
            apply_clndr_data(&mut old, data);
        }
        if old.name != cal.name {
            ct.set(i, "clndr_name", cal.name.clone());
        }
        if old.hours_per_day != cal.hours_per_day {
            ct.set(i, "day_hr_cnt", hours(1.0, cal.hours_per_day));
            ct.set(
                i,
                "week_hr_cnt",
                hours(cal.work_days_per_week() as f64, cal.hours_per_day),
            );
        }
        if old.work_week != cal.work_week
            || old.exceptions != cal.exceptions
            || old.hours_per_day != cal.hours_per_day
            || old.work_times != cal.work_times
        {
            ct.set(i, "clndr_data", to_clndr_data(cal));
        }
    }
}

fn write_task_fields(x: &mut XerFile, s: &Schedule) {
    let Some(tt) = x.table_mut("TASK") else {
        return;
    };
    let by_id: HashMap<u64, &Activity> = s.activities.iter().map(|a| (a.id, a)).collect();
    for i in 0..tt.rows.len() {
        let Some(a) = id(tt.get(&tt.rows[i], "task_id")).and_then(|t| by_id.get(&t)) else {
            continue;
        };
        let set_if = |tt: &mut Table, f: &str, v: String| {
            if tt.get(&tt.rows[i], f) != Some(v.as_str()) {
                tt.set(i, f, v);
            }
        };
        set_if(tt, "task_code", a.code.clone());
        set_if(tt, "task_name", a.name.clone());
        set_if(tt, "task_type", kind_code(a.kind).into());
        if let Some(c) = a.calendar {
            set_if(tt, "clndr_id", c.to_string());
        }
        set_if(
            tt,
            "wbs_id",
            a.wbs.map(|w| w.to_string()).unwrap_or_default(),
        );
        // Constraints: rewrite both slots only when they changed.
        let row = &tt.rows[i];
        let old: Vec<Constraint> = [("cstr_type", "cstr_date"), ("cstr_type2", "cstr_date2")]
            .iter()
            .filter_map(|(k, d)| read_constraint(tt.get(row, k), tt.get(row, d)))
            .collect();
        if old != a.constraints {
            let slots = [("cstr_type", "cstr_date"), ("cstr_type2", "cstr_date2")];
            for (n, (k, d)) in slots.into_iter().enumerate() {
                let c = a.constraints.get(n);
                tt.set(
                    i,
                    k,
                    c.map(|c| constraint_code(c.kind).to_string())
                        .unwrap_or_default(),
                );
                tt.set(i, d, c.map(constraint_date).unwrap_or_default());
            }
        }
        // Values that still say the same keep P6's own text.
        let (orig_h, rem_h) = s.duration_hours(a);
        let differs = |old: Option<f64>, new: f64| old.is_none_or(|h| (h - new).abs() > 1e-6);
        if differs(num(tt.get(&tt.rows[i], "target_drtn_hr_cnt")), orig_h) {
            tt.set(i, "target_drtn_hr_cnt", num_str(orig_h));
        }
        if a.status != Status::Completed
            && differs(num(tt.get(&tt.rows[i], "remain_drtn_hr_cnt")), rem_h)
        {
            tt.set(i, "remain_drtn_hr_cnt", num_str(rem_h));
        }
    }
}

/// Write V6's edits, schedule options and calculated dates into `x`, leaving
/// all other tables and fields as they were.
pub fn update_xer(x: &mut XerFile, s: &Schedule, r: &ScheduleResult) {
    update_xer_structure(x, s);
    if let Some(pt) = x.table_mut("PROJECT") {
        for i in 0..pt.rows.len() {
            if id(pt.get(&pt.rows[i], "proj_id")) == Some(s.project.id) {
                pt.set(i, "scd_end_date", fmt_finish(r.project_finish_date));
            }
        }
    }
    let Some(tt) = x.table_mut("TASK") else {
        return;
    };
    let by_id: HashMap<u64, &Activity> = s.activities.iter().map(|a| (a.id, a)).collect();
    let paths = s
        .options
        .float_paths
        .enabled
        .then(|| v6_cpm::paths::float_paths(s, r));
    for i in 0..tt.rows.len() {
        let Some(a) = id(tt.get(&tt.rows[i], "task_id")).and_then(|t| by_id.get(&t)) else {
            continue;
        };
        let hpd = s.calendar_for(a).hours_per_day;
        let Some(res) = r.activities.get(&a.id) else {
            continue;
        };
        if let Some(paths) = &paths {
            let (p, k) = paths
                .get(&a.id)
                .map(|&(p, k)| (p.to_string(), k.to_string()))
                .unwrap_or_default();
            tt.set(i, "float_path", p);
            tt.set(i, "float_path_order", k);
        }
        if a.status != Status::Completed {
            tt.set(i, "early_start_date", fmt_start(res.start));
            tt.set(i, "early_end_date", fmt_finish(res.finish));
            tt.set(i, "late_start_date", fmt_start(res.late_start_date));
            tt.set(i, "late_end_date", fmt_finish(res.late_finish_date));
        }
        if let Some(tf) = res.total_float_exact.or(res.total_float.map(|f| f as f64)) {
            tt.set(i, "total_float_hr_cnt", hours(tf, hpd));
        }
        if let Some(ff) = res.free_float {
            tt.set(i, "free_float_hr_cnt", hours(ff as f64, hpd));
        }
        tt.set(
            i,
            "driving_path_flag",
            if res.critical { "Y".into() } else { "N".into() },
        );
    }
}

/// Create a new XER file for a schedule that did not come from one.
/// Contains the tables V6 reads: CALENDAR, PROJECT, PROJWBS, TASK, TASKPRED.
pub fn new_xer(s: &Schedule, r: Option<&ScheduleResult>) -> XerFile {
    let today = chrono::Local::now().date_naive();
    let header = format!(
        "ERMHDR\t19.12\t{}\tProject\tV6\tV6\tdbxDatabaseNoName\tProject Management\tUSD",
        today.format("%Y-%m-%d")
    );

    let mut cal = Table::new(
        "CALENDAR",
        &[
            "clndr_id",
            "default_flag",
            "clndr_name",
            "proj_id",
            "base_clndr_id",
            "last_chng_date",
            "clndr_type",
            "day_hr_cnt",
            "week_hr_cnt",
            "month_hr_cnt",
            "year_hr_cnt",
            "rsrc_private",
            "clndr_data",
        ],
    );
    for (i, c) in s.calendars.iter().enumerate() {
        let wk = c.work_week.iter().filter(|&&w| w).count() as f64 * c.hours_per_day;
        cal.rows.push(vec![
            c.id.to_string(),
            if i == 0 { "Y".into() } else { "N".into() },
            c.name.clone(),
            String::new(),
            String::new(),
            format!("{} 00:00", today.format("%Y-%m-%d")),
            "CA_Base".into(),
            hours(1.0, c.hours_per_day),
            hours(1.0, wk),
            hours(1.0, wk * 52.0 / 12.0),
            hours(1.0, wk * 52.0),
            "N".into(),
            to_clndr_data(c),
        ]);
    }

    let cal_id = s
        .project
        .default_calendar
        .or(s.calendars.first().map(|c| c.id))
        .unwrap_or(0);
    let mut proj = Table::new(
        "PROJECT",
        &[
            "proj_id",
            "proj_short_name",
            "clndr_id",
            "plan_start_date",
            "last_recalc_date",
            "scd_end_date",
        ],
    );
    proj.rows.push(vec![
        s.project.id.to_string(),
        if s.project.code.is_empty() {
            s.project.name.clone()
        } else {
            s.project.code.clone()
        },
        cal_id.to_string(),
        fmt_start(s.project.data_date),
        fmt_start(s.project.data_date),
        r.map(|r| fmt_finish(r.project_finish_date))
            .unwrap_or_default(),
    ]);

    let mut wbs = Table::new(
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
    for w in &s.wbs {
        wbs.rows.push(vec![
            w.id.to_string(),
            s.project.id.to_string(),
            w.seq.to_string(),
            if w.parent.is_none() {
                "Y".into()
            } else {
                "N".into()
            },
            w.code.clone(),
            w.name.clone(),
            w.parent.map(|p| p.to_string()).unwrap_or_default(),
        ]);
    }

    let mut task = Table::new(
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
            "cstr_type",
            "cstr_date",
            "cstr_type2",
            "cstr_date2",
            "expect_end_date",
            "suspend_date",
            "resume_date",
        ],
    );
    for a in &s.activities {
        let c = |n: usize| a.constraints.get(n);
        let cdate = |n: usize| c(n).map(constraint_date).unwrap_or_default();
        task.rows.push(vec![
            a.id.to_string(),
            s.project.id.to_string(),
            a.wbs.map(|w| w.to_string()).unwrap_or_default(),
            a.calendar.unwrap_or(cal_id).to_string(),
            status_code(a.status).into(),
            a.code.clone(),
            a.name.clone(),
            kind_code(a.kind).into(),
            num_str(s.duration_hours(a).0),
            num_str(s.duration_hours(a).1),
            a.actual_start.map(fmt_start).unwrap_or_default(),
            a.actual_finish.map(fmt_finish).unwrap_or_default(),
            c(0).map(|c| constraint_code(c.kind).to_string())
                .unwrap_or_default(),
            cdate(0),
            c(1).map(|c| constraint_code(c.kind).to_string())
                .unwrap_or_default(),
            cdate(1),
            a.expected_finish.map(fmt_finish).unwrap_or_default(),
            a.suspend.map(fmt_start).unwrap_or_default(),
            a.resume.map(fmt_start).unwrap_or_default(),
        ]);
    }

    let mut pred = Table::new(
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
    let hours_per_day = hours_per_day_map(s);
    for (i, rel) in s.relationships.iter().enumerate() {
        let hpd = hours_per_day.get(&rel.successor).copied().unwrap_or(8.0);
        pred.rows.push(vec![
            (i + 1).to_string(),
            rel.successor.to_string(),
            rel.predecessor.to_string(),
            s.project.id.to_string(),
            s.project.id.to_string(),
            rel_code(rel.kind).into(),
            hours(rel.lag_days as f64, hpd),
        ]);
    }

    // Resources: units are "how many at once" (P6's quantity per hour).
    let mut rsrc = Table::new(
        "RSRC",
        &[
            "rsrc_id",
            "rsrc_short_name",
            "rsrc_name",
            "rsrc_type",
            "clndr_id",
        ],
    );
    let mut rate = Table::new(
        "RSRCRATE",
        &["rsrc_rate_id", "rsrc_id", "max_qty_per_hr", "start_date"],
    );
    for (i, r) in s.resources.iter().enumerate() {
        rsrc.rows.push(vec![
            r.id.to_string(),
            r.code.clone(),
            r.name.clone(),
            resource_kind_code(r.kind).into(),
            r.calendar.map(|c| c.to_string()).unwrap_or_default(),
        ]);
        if let Some(m) = r.max_units_per_day {
            rate.rows.push(vec![
                (i + 1).to_string(),
                r.id.to_string(),
                num_str(m),
                fmt_start(s.project.data_date),
            ]);
        }
    }
    let mut trsrc = Table::new(
        "TASKRSRC",
        &[
            "taskrsrc_id",
            "task_id",
            "proj_id",
            "rsrc_id",
            "target_qty_per_hr",
            "remain_qty_per_hr",
            "target_qty",
            "remain_qty",
        ],
    );
    let by_id: HashMap<u64, &Activity> = s.activities.iter().map(|a| (a.id, a)).collect();
    for (i, asg) in s.assignments.iter().enumerate() {
        let Some(&a) = by_id.get(&asg.activity) else {
            continue;
        };
        let hpd = s.calendar_for(a).hours_per_day;
        let rem = if a.status == Status::InProgress {
            a.remaining_days
        } else if a.status == Status::Completed {
            0
        } else {
            a.duration_days
        };
        trsrc.rows.push(vec![
            (i + 1).to_string(),
            asg.activity.to_string(),
            s.project.id.to_string(),
            asg.resource.to_string(),
            num_str(asg.units_per_day),
            num_str(asg.units_per_day),
            num_str(asg.units_per_day * hpd * a.duration_days as f64),
            num_str(asg.units_per_day * hpd * rem as f64),
        ]);
    }

    let mut atype = Table::new(
        "ACTVTYPE",
        &[
            "actv_code_type_id",
            "actv_short_len",
            "seq_num",
            "actv_code_type",
            "proj_id",
            "wbs_id",
            "actv_code_type_scope",
        ],
    );
    for t in &s.code_types {
        atype.rows.push(vec![
            t.id.to_string(),
            "10".into(),
            t.seq.to_string(),
            t.name.clone(),
            s.project.id.to_string(),
            String::new(),
            "AS_Project".into(),
        ]);
    }
    let mut acode = Table::new(
        "ACTVCODE",
        &[
            "actv_code_id",
            "parent_actv_code_id",
            "actv_code_type_id",
            "actv_code_name",
            "short_name",
            "seq_num",
            "color",
        ],
    );
    for v in &s.code_values {
        acode.rows.push(vec![
            v.id.to_string(),
            String::new(),
            v.code_type.to_string(),
            v.name.clone(),
            v.short_name.clone(),
            v.seq.to_string(),
            String::new(),
        ]);
    }
    let mut tables = vec![cal, proj, wbs, rsrc, rate];
    if !s.code_types.is_empty() {
        tables.extend([atype, acode]);
    }
    tables.extend([task, pred, trsrc]);
    let mut x = XerFile {
        header,
        tables,
        encoding: Encoding::Utf8,
        crlf: true,
    };
    match r {
        Some(r) => update_xer(&mut x, s, r),
        None => {
            store_options(&mut x, s);
            store_level(&mut x, s);
        }
    }
    x
}
