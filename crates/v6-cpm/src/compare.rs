//! Compare V6's calculated dates with reference dates stored in an imported
//! file (for example, the dates P6 wrote into an XER export). Every real
//! export therefore doubles as a test case for the engine.

use crate::ScheduleResult;
use chrono::NaiveDate;
use v6_core::{ActivityId, Schedule, Status};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    EarlyStart,
    EarlyFinish,
    LateStart,
    LateFinish,
    TotalFloat,
}

impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Field::EarlyStart => "Early start",
            Field::EarlyFinish => "Early finish",
            Field::LateStart => "Late start",
            Field::LateFinish => "Late finish",
            Field::TotalFloat => "Total float",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Mismatch {
    pub activity: ActivityId,
    pub field: Field,
    pub v6: String,
    pub reference: String,
}

#[derive(Debug, Clone, Default)]
pub struct Comparison {
    /// Activities that had reference dates and were compared.
    pub compared: usize,
    /// Activities whose every compared field matched.
    pub matched: usize,
    pub mismatches: Vec<Mismatch>,
}

impl Comparison {
    pub fn has_reference(&self) -> bool {
        self.compared > 0
    }
}

pub fn compare(s: &Schedule, r: &ScheduleResult) -> Comparison {
    let mut out = Comparison::default();
    for a in &s.activities {
        // Completed work is fixed by actuals; nothing to recalculate.
        if a.status == Status::Completed {
            continue;
        }
        let (Some(reference), Some(res)) = (a.reference.as_ref(), r.activities.get(&a.id)) else {
            continue;
        };
        let mut found = 0;
        let mut ok = true;
        let mut date = |field: Field, v6: NaiveDate, rf: Option<NaiveDate>| {
            if let Some(rf) = rf {
                found += 1;
                if rf != v6 {
                    ok = false;
                    out.mismatches.push(Mismatch {
                        activity: a.id,
                        field,
                        v6: v6.to_string(),
                        reference: rf.to_string(),
                    });
                }
            }
        };
        // For in-progress work P6 reports the actual start as the start.
        if a.status == Status::NotStarted {
            date(Field::EarlyStart, res.start, reference.early_start);
        }
        date(Field::EarlyFinish, res.finish, reference.early_finish);
        if a.status == Status::NotStarted {
            date(Field::LateStart, res.late_start_date, reference.late_start);
        }
        date(
            Field::LateFinish,
            res.late_finish_date,
            reference.late_finish,
        );
        if let (Some(tf), Some(rtf)) = (res.total_float_exact, reference.total_float_days) {
            found += 1;
            if (tf - rtf).abs() > 0.05 {
                ok = false;
                out.mismatches.push(Mismatch {
                    activity: a.id,
                    field: Field::TotalFloat,
                    v6: if tf.fract() == 0.0 {
                        format!("{tf}")
                    } else {
                        format!("{tf:.2}")
                    },
                    reference: format!("{rtf:.1}"),
                });
            }
        }
        if found > 0 {
            out.compared += 1;
            if ok {
                out.matched += 1;
            }
        }
    }
    out
}
