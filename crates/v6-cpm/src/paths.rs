//! Multiple float paths, as in P6: the activities leading to an end
//! activity, split into paths numbered from the most critical.
//!
//! Each activity's float relative to the end activity is how far it can
//! slip before it delays that activity (the smallest sum of relationship
//! gaps along any route to it). Path 1 is the chain of driving links into
//! the end activity; each later path is the chain, among activities not yet
//! on a path, with the next-smallest float. With "free float" the relative
//! float ranks the paths; with "total float" each activity's total float
//! does.

use crate::ScheduleResult;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use v6_core::{ActivityId, ActivityKind, Schedule, Status};

/// Float path number and order within the path, both from 1.
pub type FloatPathMap = HashMap<ActivityId, (u32, u32)>;

/// The end activity the paths lead to: the chosen one, or the unfinished
/// activity that finishes last (critical first, then by ID).
pub fn end_activity(s: &Schedule, r: &ScheduleResult) -> Option<ActivityId> {
    let o = s.options.float_paths;
    if let Some(e) = o.end.filter(|e| r.activities.contains_key(e)) {
        return Some(e);
    }
    s.activities
        .iter()
        .filter(|a| !summary(a.kind) && a.status != Status::Completed)
        .filter_map(|a| r.activities.get(&a.id).map(|x| (a, x)))
        .max_by(|(a, x), (b, y)| {
            x.early_finish
                .cmp(&y.early_finish)
                .then(x.critical.cmp(&y.critical))
                .then(b.code.cmp(&a.code))
        })
        .map(|(a, _)| a.id)
}

fn summary(k: ActivityKind) -> bool {
    matches!(k, ActivityKind::LevelOfEffort | ActivityKind::WbsSummary)
}

/// Number the float paths of a scheduled project (see the module notes).
pub fn float_paths(s: &Schedule, r: &ScheduleResult) -> FloatPathMap {
    let mut out = FloatPathMap::new();
    let Some(end) = end_activity(s, r) else {
        return out;
    };
    let o = s.options.float_paths;
    let n = s.activities.len();
    let index: HashMap<ActivityId, usize> = s
        .activities
        .iter()
        .enumerate()
        .map(|(i, a)| (a.id, i))
        .collect();
    let on = |i: usize| {
        let a = &s.activities[i];
        !summary(a.kind) && a.status != Status::Completed && r.activities.contains_key(&a.id)
    };
    // Links between activities that can be on a path, with their gaps.
    let mut preds: Vec<Vec<(usize, i64)>> = vec![Vec::new(); n];
    let mut succs: Vec<Vec<(usize, i64)>> = vec![Vec::new(); n];
    for (rel, gap) in s.relationships.iter().zip(&r.relationship_gaps) {
        let (Some(&p), Some(&q), Some(g)) =
            (index.get(&rel.predecessor), index.get(&rel.successor), *gap)
        else {
            continue;
        };
        if on(p) && on(q) {
            preds[q].push((p, g.max(0)));
            succs[p].push((q, g.max(0)));
        }
    }

    // Float relative to the end activity (shortest gap sum, Dijkstra).
    let mut rel = vec![i64::MAX; n];
    let Some(&e) = index.get(&end) else {
        return out;
    };
    rel[e] = 0;
    let mut heap = BinaryHeap::from([Reverse((0i64, e))]);
    while let Some(Reverse((f, q))) = heap.pop() {
        if f > rel[q] {
            continue;
        }
        for &(p, g) in &preds[q] {
            let nf = f.saturating_add(g);
            if nf < rel[p] {
                rel[p] = nf;
                heap.push(Reverse((nf, p)));
            }
        }
    }

    let result = |i: usize| &r.activities[&s.activities[i].id];
    let key = |i: usize| -> f64 {
        if o.by_total_float {
            result(i).total_float_exact.unwrap_or(f64::MAX)
        } else {
            rel[i] as f64
        }
    };
    let same = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let mut cands: Vec<usize> = (0..n).filter(|&i| rel[i] != i64::MAX).collect();
    cands.sort_by(|&a, &b| {
        key(a)
            .total_cmp(&key(b))
            .then(result(b).early_finish.cmp(&result(a).early_finish))
            .then(s.activities[a].code.cmp(&s.activities[b].code))
    });

    let mut path_of = vec![0u32; n];
    let mut path = 0u32;
    for &seed in &cands {
        if path_of[seed] != 0 {
            continue;
        }
        if o.max_paths > 0 && path >= o.max_paths {
            break;
        }
        path += 1;
        let mut members = vec![seed];
        path_of[seed] = path;
        // Follow driving links both ways through activities of equal rank.
        // Among several, take the latest-finishing predecessor (the one
        // nearest the end) and the earliest successor.
        for backward in [true, false] {
            let mut cur = seed;
            loop {
                let links = if backward { &preds[cur] } else { &succs[cur] };
                let next = links
                    .iter()
                    .filter(|&&(j, g)| g == 0 && path_of[j] == 0 && same(key(j), key(cur)))
                    .map(|&(j, _)| j)
                    .min_by(|&a, &b| {
                        let (ra, rb) = (result(a), result(b));
                        let o = if backward {
                            rb.early_finish.cmp(&ra.early_finish)
                        } else {
                            ra.early_start.cmp(&rb.early_start)
                        };
                        o.then(s.activities[a].code.cmp(&s.activities[b].code))
                    });
                let Some(j) = next else { break };
                path_of[j] = path;
                members.push(j);
                cur = j;
            }
        }
        members.sort_by(|&a, &b| {
            let (ra, rb) = (result(a), result(b));
            ra.early_start
                .cmp(&rb.early_start)
                .then(ra.early_finish.cmp(&rb.early_finish))
                .then(s.activities[a].code.cmp(&s.activities[b].code))
        });
        for (k, &i) in members.iter().enumerate() {
            out.insert(s.activities[i].id, (path, k as u32 + 1));
        }
    }
    out
}
