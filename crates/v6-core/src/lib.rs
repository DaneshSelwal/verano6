//! Verano 6 (V6) core data model.
//!
//! Scheduling in V6 v1 works at whole working-day granularity. Times are
//! represented as `NaiveDate` *instants* meaning "the start of that day".
//! A finish is therefore exclusive: an activity that works only on Monday
//! starts at Monday and finishes at Tuesday. [`Calendar::last_work_day`]
//! turns an exclusive finish back into the inclusive date people expect.

pub mod calendar;

pub use calendar::Calendar;
use chrono::NaiveDate;
use std::collections::HashMap;

pub type ActivityId = u64;

/// The longest duration or lag V6 works with, in working days (about 380
/// years). Files are clamped to it, so damaged values can't stall the app.
pub const MAX_WORK_DAYS: i64 = 100_000;
pub type WbsId = u64;
pub type CalendarId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActivityKind {
    Task,
    StartMilestone,
    FinishMilestone,
    /// Level of effort: spans from the activities linked to its start to
    /// the activities linked to its finish. It never drives other work.
    LevelOfEffort,
    /// WBS summary: spans the earliest start to the latest finish of the
    /// activities in its WBS element and below. Its own links are ignored.
    WbsSummary,
    ResourceDependent,
}

impl ActivityKind {
    pub const ALL: [Self; 6] = [
        Self::Task,
        Self::ResourceDependent,
        Self::LevelOfEffort,
        Self::StartMilestone,
        Self::FinishMilestone,
        Self::WbsSummary,
    ];
    pub fn is_milestone(self) -> bool {
        matches!(self, Self::StartMilestone | Self::FinishMilestone)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Task => "Task",
            Self::StartMilestone => "Start milestone",
            Self::FinishMilestone => "Finish milestone",
            Self::LevelOfEffort => "Level of effort",
            Self::WbsSummary => "WBS summary",
            Self::ResourceDependent => "Resource dependent",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    NotStarted,
    InProgress,
    Completed,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::NotStarted => "Not started",
            Self::InProgress => "In progress",
            Self::Completed => "Completed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RelType {
    FinishToStart,
    StartToStart,
    FinishToFinish,
    StartToFinish,
}

impl RelType {
    pub const ALL: [Self; 4] = [
        Self::FinishToStart,
        Self::StartToStart,
        Self::FinishToFinish,
        Self::StartToFinish,
    ];
    pub fn code(self) -> &'static str {
        match self {
            Self::FinishToStart => "FS",
            Self::StartToStart => "SS",
            Self::FinishToFinish => "FF",
            Self::StartToFinish => "SF",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConstraintKind {
    StartOn,
    StartOnOrAfter,
    StartOnOrBefore,
    FinishOn,
    FinishOnOrAfter,
    FinishOnOrBefore,
    MandatoryStart,
    MandatoryFinish,
    AsLateAsPossible,
}

impl ConstraintKind {
    pub const ALL: [Self; 9] = [
        Self::StartOn,
        Self::StartOnOrAfter,
        Self::StartOnOrBefore,
        Self::FinishOn,
        Self::FinishOnOrAfter,
        Self::FinishOnOrBefore,
        Self::MandatoryStart,
        Self::MandatoryFinish,
        Self::AsLateAsPossible,
    ];

    /// Whether the constraint date is a finish date (inclusive day).
    pub fn is_finish(self) -> bool {
        matches!(
            self,
            Self::FinishOn | Self::FinishOnOrAfter | Self::FinishOnOrBefore | Self::MandatoryFinish
        )
    }

    /// Whether the constraint needs a date.
    pub fn has_date(self) -> bool {
        self != Self::AsLateAsPossible
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::StartOn => "Start on",
            Self::StartOnOrAfter => "Start on or after",
            Self::StartOnOrBefore => "Start on or before",
            Self::FinishOn => "Finish on",
            Self::FinishOnOrAfter => "Finish on or after",
            Self::FinishOnOrBefore => "Finish on or before",
            Self::MandatoryStart => "Mandatory start",
            Self::MandatoryFinish => "Mandatory finish",
            Self::AsLateAsPossible => "As late as possible",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Constraint {
    pub kind: ConstraintKind,
    /// Constraint date. Unused for `AsLateAsPossible`.
    pub date: Option<NaiveDate>,
}

/// Dates calculated by another tool (P6) and stored in an imported file.
/// Inclusive dates, as displayed by that tool. Used only for comparison.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReferenceDates {
    pub early_start: Option<NaiveDate>,
    pub early_finish: Option<NaiveDate>,
    pub late_start: Option<NaiveDate>,
    pub late_finish: Option<NaiveDate>,
    pub total_float_days: Option<f64>,
    pub free_float_days: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    pub id: ActivityId,
    pub code: String,
    pub name: String,
    pub wbs: Option<WbsId>,
    pub calendar: Option<CalendarId>,
    pub kind: ActivityKind,
    pub status: Status,
    /// Original (planned) duration in working days.
    pub duration_days: i64,
    /// Remaining duration in working days (used when in progress).
    pub remaining_days: i64,
    pub actual_start: Option<NaiveDate>,
    /// Inclusive actual finish date.
    pub actual_finish: Option<NaiveDate>,
    pub constraints: Vec<Constraint>,
    /// Inclusive date the remaining work is expected to finish (used when
    /// [`ScheduleOptions::use_expected_finish`] is on).
    pub expected_finish: Option<NaiveDate>,
    /// Progress is suspended from the start of this day …
    pub suspend: Option<NaiveDate>,
    /// … and resumes at the start of this day.
    pub resume: Option<NaiveDate>,
    pub reference: Option<ReferenceDates>,
    /// Activity code values, by code type.
    pub codes: std::collections::BTreeMap<CodeTypeId, CodeValueId>,
}

pub type CodeTypeId = u64;
pub type CodeValueId = u64;

/// An activity code type, such as "Phase" or "Responsibility".
#[derive(Debug, Clone, PartialEq)]
pub struct CodeType {
    pub id: CodeTypeId,
    pub name: String,
    pub seq: i64,
}

/// One value of an activity code type, such as "DES  Design".
#[derive(Debug, Clone, PartialEq)]
pub struct CodeValue {
    pub id: CodeValueId,
    pub code_type: CodeTypeId,
    pub short_name: String,
    pub name: String,
    pub seq: i64,
}

impl CodeValue {
    /// "SHORT  Description", or just one of them when they match.
    pub fn label(&self) -> String {
        if self.name.is_empty() || self.name == self.short_name {
            self.short_name.clone()
        } else {
            format!("{}  {}", self.short_name, self.name)
        }
    }
}

impl Activity {
    pub fn new(
        id: ActivityId,
        code: impl Into<String>,
        name: impl Into<String>,
        duration_days: i64,
    ) -> Self {
        Self {
            id,
            code: code.into(),
            name: name.into(),
            wbs: None,
            calendar: None,
            kind: ActivityKind::Task,
            status: Status::NotStarted,
            duration_days,
            remaining_days: duration_days,
            actual_start: None,
            actual_finish: None,
            constraints: Vec::new(),
            expected_finish: None,
            suspend: None,
            resume: None,
            reference: None,
            codes: Default::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Relationship {
    pub predecessor: ActivityId,
    pub successor: ActivityId,
    pub kind: RelType,
    /// Lag in working days of the successor's calendar. May be negative.
    pub lag_days: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Wbs {
    pub id: WbsId,
    pub parent: Option<WbsId>,
    pub code: String,
    pub name: String,
    pub seq: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub id: u64,
    pub code: String,
    pub name: String,
    /// Data date (status date): nothing remaining can start before it.
    pub data_date: NaiveDate,
    pub default_calendar: Option<CalendarId>,
    /// "Must finish by": when set, late dates are calculated back from this
    /// inclusive date instead of the calculated project finish.
    pub must_finish_by: Option<NaiveDate>,
}

/// How the remaining work of an activity that started out of sequence is
/// scheduled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProgressLogic {
    /// Remaining work waits until its predecessors allow it.
    #[default]
    RetainedLogic,
    /// Logic to a started activity is ignored; its remaining work goes on
    /// from the data date.
    ProgressOverride,
    /// Both passes use the actual dates; remaining work goes on from the
    /// data date.
    ActualDates,
}

impl ProgressLogic {
    pub const ALL: [Self; 3] = [
        Self::RetainedLogic,
        Self::ProgressOverride,
        Self::ActualDates,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::RetainedLogic => "Retained logic",
            Self::ProgressOverride => "Progress override",
            Self::ActualDates => "Actual dates",
        }
    }
}

/// How total float is calculated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FloatKind {
    /// Late start − early start.
    Start,
    /// Late finish − early finish.
    #[default]
    Finish,
    /// The smaller of start float and finish float.
    Smallest,
}

impl FloatKind {
    pub const ALL: [Self; 3] = [Self::Start, Self::Finish, Self::Smallest];
    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "Start float",
            Self::Finish => "Finish float",
            Self::Smallest => "Smallest of start and finish float",
        }
    }
}

/// How critical activities are identified.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CriticalBy {
    /// Total float less than or equal to this many working days.
    TotalFloat(f64),
    /// Activities on the longest path: those finishing at the project finish
    /// and every activity that drives them.
    LongestPath,
}

impl Default for CriticalBy {
    fn default() -> Self {
        Self::TotalFloat(0.0)
    }
}

/// Which calendar counts the working days of a relationship lag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LagCalendar {
    Successor,
    /// P6's default for a new project.
    #[default]
    Predecessor,
    /// Every day counts.
    TwentyFourHour,
    ProjectDefault,
}

impl LagCalendar {
    pub const ALL: [Self; 4] = [
        Self::Successor,
        Self::Predecessor,
        Self::TwentyFourHour,
        Self::ProjectDefault,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Successor => "Successor activity calendar",
            Self::Predecessor => "Predecessor activity calendar",
            Self::TwentyFourHour => "24-hour calendar (every day)",
            Self::ProjectDefault => "Project default calendar",
        }
    }
}

/// Scheduling options. The defaults match a new project in P6.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScheduleOptions {
    pub progress: ProgressLogic,
    pub float: FloatKind,
    pub critical: CriticalBy,
    /// Activities with no successor get no float beyond their own finish.
    pub open_ended_critical: bool,
    pub lag_calendar: LagCalendar,
    /// Finish in-progress and unstarted work on its expected finish date.
    pub use_expected_finish: bool,
    /// For a start-to-start link from an activity that started out of
    /// sequence, count the lag from its remaining early start (less the lag
    /// already used up) instead of its actual start.
    pub ss_lag_from_early_start: bool,
    /// Multiple float paths (P6's "calculate multiple float paths").
    pub float_paths: FloatPaths,
    /// Ignore relationships to and from other projects (their external
    /// dates no longer hold activities back).
    pub ignore_external: bool,
}

/// Settings for multiple float paths.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloatPaths {
    /// Calculate the paths when scheduling and save them to the XER.
    pub enabled: bool,
    /// Rank paths by total float; otherwise by free float (driving logic).
    pub by_total_float: bool,
    /// Most paths to number; 0 means no limit.
    pub max_paths: u32,
    /// The activity the paths lead to; the project's last activity if
    /// `None`.
    pub end: Option<ActivityId>,
}

impl Default for FloatPaths {
    fn default() -> Self {
        Self {
            enabled: false,
            by_total_float: true,
            max_paths: 10,
            end: None,
        }
    }
}

impl Default for ScheduleOptions {
    fn default() -> Self {
        Self {
            progress: ProgressLogic::default(),
            float: FloatKind::default(),
            critical: CriticalBy::default(),
            open_ended_critical: false,
            lag_calendar: LagCalendar::default(),
            use_expected_finish: true,
            ss_lag_from_early_start: true,
            float_paths: FloatPaths::default(),
            ignore_external: false,
        }
    }
}

/// A field that orders activities during leveling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelKey {
    EarlyStart,
    EarlyFinish,
    LateStart,
    LateFinish,
    TotalFloat,
    ActivityId,
}

impl LevelKey {
    pub const ALL: [Self; 6] = [
        Self::EarlyStart,
        Self::EarlyFinish,
        Self::LateStart,
        Self::LateFinish,
        Self::TotalFloat,
        Self::ActivityId,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::EarlyStart => "Early start",
            Self::EarlyFinish => "Early finish",
            Self::LateStart => "Late start",
            Self::LateFinish => "Late finish",
            Self::TotalFloat => "Total float",
            Self::ActivityId => "Activity ID",
        }
    }
}

/// Resource leveling settings, kept with the project like P6 does.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LevelSettings {
    /// Only delay activities within their total float; anything that would
    /// need more is left in place (and stays over-allocated).
    pub within_float: bool,
    /// With `within_float`: keep at least this many working days of float.
    pub preserve_min_float: i64,
    /// With `within_float`: when an activity cannot fit within its float,
    /// allow its resources this much more than their limit (percent) before
    /// giving up.
    pub max_overallocation_pct: f64,
    /// Level only these resources; `None` levels every resource with a limit.
    pub resources: Option<Vec<ResourceId>>,
    /// Leveling priorities, most important first, each ascending (`false`) or
    /// descending (`true`). Ties, and an empty list, fall back to late start,
    /// total float, early start and activity ID.
    pub priority: Vec<(LevelKey, bool)>,
}

pub type ResourceId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceKind {
    Labor,
    Nonlabor,
    /// Materials are tracked but never levelled.
    Material,
}

impl ResourceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Labor => "Labour",
            Self::Nonlabor => "Equipment",
            Self::Material => "Material",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Resource {
    pub id: ResourceId,
    pub code: String,
    pub name: String,
    pub kind: ResourceKind,
    /// Most units available per working day. `None` = unlimited.
    pub max_units_per_day: Option<f64>,
    /// The resource's own calendar. Resource-dependent activities are
    /// scheduled on it.
    pub calendar: Option<CalendarId>,
}

impl Resource {
    pub fn is_levelled(&self) -> bool {
        self.kind != ResourceKind::Material && self.max_units_per_day.is_some()
    }
}

/// A resource working on an activity at a steady rate for its whole duration.
#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    pub activity: ActivityId,
    pub resource: ResourceId,
    pub units_per_day: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Schedule {
    pub project: Project,
    pub calendars: Vec<Calendar>,
    pub wbs: Vec<Wbs>,
    pub activities: Vec<Activity>,
    pub relationships: Vec<Relationship>,
    pub resources: Vec<Resource>,
    pub assignments: Vec<Assignment>,
    pub options: ScheduleOptions,
    pub level: LevelSettings,
    pub code_types: Vec<CodeType>,
    pub code_values: Vec<CodeValue>,
    /// Part-day durations and lags, in hours, as read from P6.
    pub hours: ExactHours,
    /// Dates set by links to activities in other projects.
    pub external: HashMap<ActivityId, ExternalDates>,
    /// Links to and from activities in other projects.
    pub external_links: Vec<ExternalLink>,
}

/// Limits from activities in other projects, as P6's external early start
/// and external late finish: the activity can't start before the first, and
/// must finish by the second for the other project to keep its dates. They
/// act like a "start on or after" and a "finish on or before" constraint.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExternalDates {
    pub early_start: Option<NaiveDate>,
    /// Inclusive.
    pub late_finish: Option<NaiveDate>,
}

/// A relationship between one of this project's activities and an activity
/// in another project. V6 schedules one project at a time, so the link acts
/// through the activity's [`ExternalDates`]; it is kept in the file as is.
#[derive(Debug, Clone, PartialEq)]
pub struct ExternalLink {
    /// This project's activity.
    pub activity: ActivityId,
    /// The other activity's project, ID and name, where the file has them.
    pub other_project: String,
    pub other_code: String,
    pub other_name: String,
    /// The other activity is the predecessor; otherwise the successor.
    pub from_other: bool,
    pub kind: RelType,
    pub lag_days: i64,
}

/// Durations and lags that aren't whole days, kept in hours so they can be
/// scheduled exactly. An entry only applies while the whole-day value it
/// rounds to is unchanged; editing the activity or link in days replaces it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExactHours {
    /// Activity → (original, remaining) hours.
    pub durations: std::collections::HashMap<ActivityId, (f64, f64)>,
    /// (predecessor, successor, type) → lag hours.
    pub lags: std::collections::HashMap<(ActivityId, ActivityId, RelType), f64>,
}

impl ExactHours {
    pub fn is_empty(&self) -> bool {
        self.durations.is_empty() && self.lags.is_empty()
    }
}

/// Whole working days for `hours` on a calendar with `hours_per_day`.
pub fn days_for_hours(hours: f64, hours_per_day: f64) -> i64 {
    (hours / hours_per_day.max(0.01)).round() as i64
}

/// A duration typed in days, possibly part days: the whole-day value and,
/// for part days, the exact hours (to the half hour).
pub fn split_days(days: f64, hours_per_day: f64) -> (i64, Option<f64>) {
    let hpd = hours_per_day.max(0.01);
    let hours = ((days.max(0.0) * hpd * 2.0).round() / 2.0).min(MAX_WORK_DAYS as f64 * hpd);
    let whole = days_for_hours(hours, hpd);
    let exact = ((hours - whole as f64 * hpd).abs() > 1e-6).then_some(hours);
    (whole, exact)
}

impl Schedule {
    pub fn new(project: Project) -> Self {
        Self {
            project,
            calendars: vec![Calendar::standard(0)],
            wbs: Vec::new(),
            activities: Vec::new(),
            relationships: Vec::new(),
            resources: Vec::new(),
            assignments: Vec::new(),
            options: ScheduleOptions::default(),
            level: LevelSettings::default(),
            code_types: Vec::new(),
            code_values: Vec::new(),
            hours: ExactHours::default(),
            external: HashMap::new(),
            external_links: Vec::new(),
        }
    }

    /// An activity's dates from other projects, unless the options say to
    /// ignore them.
    pub fn external_dates(&self, id: ActivityId) -> Option<&ExternalDates> {
        if self.options.ignore_external {
            return None;
        }
        self.external.get(&id)
    }

    pub fn resource(&self, id: ResourceId) -> Option<&Resource> {
        self.resources.iter().find(|r| r.id == id)
    }

    /// The calendar an activity is scheduled on, falling back to the project
    /// default, then the first calendar, then a standard Mon–Fri calendar.
    /// Exact (original, remaining) hours of an activity, if it has part-day
    /// durations that still match its whole-day durations.
    pub fn exact_duration_hours(&self, a: &Activity) -> Option<(f64, f64)> {
        let &(orig, rem) = self.hours.durations.get(&a.id)?;
        let hpd = self.calendar_for(a).hours_per_day;
        (days_for_hours(orig, hpd).clamp(0, MAX_WORK_DAYS) == a.duration_days
            && (a.status != Status::InProgress
                || days_for_hours(rem, hpd).clamp(0, MAX_WORK_DAYS) == a.remaining_days))
            .then_some((orig, rem))
    }

    /// Original and remaining duration in hours: the exact part-day hours
    /// when they apply, otherwise whole days of the activity's calendar.
    pub fn duration_hours(&self, a: &Activity) -> (f64, f64) {
        self.exact_duration_hours(a).unwrap_or_else(|| {
            let hpd = self.calendar_for(a).hours_per_day;
            (a.duration_days as f64 * hpd, a.remaining_days as f64 * hpd)
        })
    }

    /// Exact lag hours of a relationship, if it still matches its whole-day lag.
    pub fn exact_lag_hours(&self, r: &Relationship) -> Option<f64> {
        let &h = self.hours.lags.get(&(r.predecessor, r.successor, r.kind))?;
        let hpd = self
            .activity(r.successor)
            .map_or(self.default_calendar().hours_per_day, |a| {
                self.calendar_for(a).hours_per_day
            });
        (days_for_hours(h, hpd).clamp(-MAX_WORK_DAYS, MAX_WORK_DAYS) == r.lag_days).then_some(h)
    }

    pub fn calendar_for(&self, activity: &Activity) -> &Calendar {
        static STANDARD: std::sync::OnceLock<Calendar> = std::sync::OnceLock::new();
        let find =
            |id: Option<CalendarId>| id.and_then(|id| self.calendars.iter().find(|c| c.id == id));
        find(activity.calendar)
            .or_else(|| find(self.project.default_calendar))
            .or_else(|| self.calendars.first())
            .unwrap_or_else(|| STANDARD.get_or_init(|| Calendar::standard(0)))
    }

    /// The calendar each activity is scheduled on, in `activities` order:
    /// its own (see [`Schedule::calendar_for`]), except that a
    /// resource-dependent activity works on the calendar of its first
    /// assigned resource that has one, as in P6.
    pub fn scheduling_calendars(&self) -> Vec<&Calendar> {
        let mut by_resource: HashMap<ActivityId, CalendarId> = HashMap::new();
        if self
            .activities
            .iter()
            .any(|a| a.kind == ActivityKind::ResourceDependent)
        {
            let cal_of: HashMap<ResourceId, CalendarId> = self
                .resources
                .iter()
                .filter_map(|r| Some((r.id, r.calendar?)))
                .collect();
            for asg in &self.assignments {
                if let Some(&c) = cal_of.get(&asg.resource) {
                    by_resource.entry(asg.activity).or_insert(c);
                }
            }
        }
        self.activities
            .iter()
            .map(|a| {
                by_resource
                    .get(&a.id)
                    .filter(|_| a.kind == ActivityKind::ResourceDependent)
                    .and_then(|c| self.calendars.iter().find(|k| k.id == *c))
                    .unwrap_or_else(|| self.calendar_for(a))
            })
            .collect()
    }

    /// The project's default calendar (see [`Schedule::calendar_for`]).
    pub fn default_calendar(&self) -> &Calendar {
        static STANDARD: std::sync::OnceLock<Calendar> = std::sync::OnceLock::new();
        self.project
            .default_calendar
            .and_then(|id| self.calendars.iter().find(|c| c.id == id))
            .or_else(|| self.calendars.first())
            .unwrap_or_else(|| STANDARD.get_or_init(|| Calendar::standard(0)))
    }

    pub fn activity(&self, id: ActivityId) -> Option<&Activity> {
        self.activities.iter().find(|a| a.id == id)
    }
}

#[cfg(test)]
mod split_days_tests {
    #[test]
    fn split_days_rounds_to_half_hours() {
        use super::split_days;
        assert_eq!(split_days(2.0, 8.0), (2, None));
        assert_eq!(split_days(1.5, 8.0), (2, Some(12.0)));
        assert_eq!(split_days(0.25, 8.0), (0, Some(2.0)));
        assert_eq!(split_days(1.01, 8.0), (1, None)); // 8.08 h → 8 h
        assert_eq!(split_days(-3.0, 8.0), (0, None));
    }
}
