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

pub type ActivityId = u64;
pub type WbsId = u64;
pub type CalendarId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActivityKind {
    Task,
    StartMilestone,
    FinishMilestone,
    /// Level of effort. v1 schedules it like an ordinary task.
    LevelOfEffort,
    /// WBS summary activity. v1 schedules it like an ordinary task.
    WbsSummary,
    ResourceDependent,
}

impl ActivityKind {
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

#[derive(Debug, Clone)]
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
    pub reference: Option<ReferenceDates>,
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
            reference: None,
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

#[derive(Debug, Clone)]
pub struct Wbs {
    pub id: WbsId,
    pub parent: Option<WbsId>,
    pub code: String,
    pub name: String,
    pub seq: i64,
}

#[derive(Debug, Clone)]
pub struct Project {
    pub id: u64,
    pub code: String,
    pub name: String,
    /// Data date (status date): nothing remaining can start before it.
    pub data_date: NaiveDate,
    pub default_calendar: Option<CalendarId>,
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

#[derive(Debug, Clone)]
pub struct Schedule {
    pub project: Project,
    pub calendars: Vec<Calendar>,
    pub wbs: Vec<Wbs>,
    pub activities: Vec<Activity>,
    pub relationships: Vec<Relationship>,
    pub resources: Vec<Resource>,
    pub assignments: Vec<Assignment>,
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
        }
    }

    pub fn resource(&self, id: ResourceId) -> Option<&Resource> {
        self.resources.iter().find(|r| r.id == id)
    }

    /// The calendar an activity is scheduled on, falling back to the project
    /// default, then the first calendar, then a standard Mon–Fri calendar.
    pub fn calendar_for(&self, activity: &Activity) -> &Calendar {
        static STANDARD: std::sync::OnceLock<Calendar> = std::sync::OnceLock::new();
        let find =
            |id: Option<CalendarId>| id.and_then(|id| self.calendars.iter().find(|c| c.id == id));
        find(activity.calendar)
            .or_else(|| find(self.project.default_calendar))
            .or_else(|| self.calendars.first())
            .unwrap_or_else(|| STANDARD.get_or_init(|| Calendar::standard(0)))
    }

    pub fn activity(&self, id: ActivityId) -> Option<&Activity> {
        self.activities.iter().find(|a| a.id == id)
    }
}
