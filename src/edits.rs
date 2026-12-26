//! The path every change takes: UI edit → coalescing → Windows → read-back.

use crate::model::{ControlError, ControlId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Value(u32),
    Mute(bool),
}

/// One requested change. `commit` is false while a slider is still moving.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub id: ControlId,
    pub change: Change,
    pub commit: bool,
    /// Increases with every edit, so late results can be recognised.
    pub seq: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    pub value: u32,
    pub muted: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub reading: Option<Reading>,
    pub error: Option<ControlError>,
}

/// A group of Windows settings. The real ones live in `win`, fakes live in tests.
pub trait Backend {
    fn write(&mut self, id: &ControlId, change: Change, commit: bool) -> Result<(), ControlError>;
    fn read(&mut self, id: &ControlId) -> Result<Reading, ControlError>;
}

/// Drops edits made pointless by a later one, keeping order and every final commit.
pub fn coalesce(edits: Vec<Edit>) -> Vec<Edit> {
    let mut kept: Vec<Edit> = Vec::with_capacity(edits.len());
    for edit in edits.into_iter().rev() {
        let same = |k: &Edit| {
            k.id == edit.id
                && std::mem::discriminant(&k.change) == std::mem::discriminant(&edit.change)
                && (k.commit || !edit.commit)
        };
        if !kept.iter().any(same) {
            kept.push(edit);
        }
    }
    kept.reverse();
    kept
}

/// Writes one edit and reads back what Windows actually has now.
pub fn apply(backend: &mut dyn Backend, edit: &Edit) -> Outcome {
    let written = backend.write(&edit.id, edit.change, edit.commit);
    let reading = backend.read(&edit.id).ok();
    let error = written.err().or_else(|| {
        // Audio drivers and panels may round to their own steps; the reading shows that.
        // Shared input settings are exact, so a difference means the write was ignored.
        let exact = edit.id.is_shared_input();
        match (edit.change, reading) {
            (Change::Value(v), Some(r)) if exact && r.value != v => Some(ControlError::NotApplied),
            (Change::Mute(m), Some(r)) if r.muted.is_some_and(|now| now != m) => {
                Some(ControlError::NotApplied)
            }
            (_, None) => Some(ControlError::TargetGone),
            _ => None,
        }
    });
    Outcome { reading, error }
}

/// Remembers the value before the last deliberate pointer speed change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpeedHistory {
    undo: Option<u8>,
    gesture_start: Option<u8>,
}

impl SpeedHistory {
    /// Called for every slider movement; only the first one records the start.
    pub fn preview(&mut self, before: u8) {
        self.gesture_start.get_or_insert(before);
    }

    pub fn commit(&mut self, before: u8, after: u8) {
        let start = self.gesture_start.take().unwrap_or(before);
        if start != after {
            self.undo = Some(start);
        }
    }

    pub fn can_undo(&self) -> Option<u8> {
        self.undo
    }

    pub fn take_undo(&mut self) -> Option<u8> {
        self.gesture_start = None;
        self.undo.take()
    }

    /// The write failed or another program changed the speed, so undo would surprise.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    pub fn in_gesture(&self) -> bool {
        self.gesture_start.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// In-memory stand-in for Windows.
    #[derive(Default)]
    struct Fake {
        values: HashMap<ControlId, Reading>,
        writes: Vec<(ControlId, Change, bool)>,
        refuse: bool,
        ignore: bool,
    }

    impl Fake {
        fn with(id: ControlId, value: u32, muted: Option<bool>) -> Self {
            let mut f = Self::default();
            f.values.insert(id, Reading { value, muted });
            f
        }
    }

    impl Backend for Fake {
        fn write(
            &mut self,
            id: &ControlId,
            change: Change,
            commit: bool,
        ) -> Result<(), ControlError> {
            if self.refuse {
                return Err(ControlError::Os("access denied".into()));
            }
            let r = self.values.get_mut(id).ok_or(ControlError::TargetGone)?;
            if !self.ignore {
                match change {
                    Change::Value(v) => r.value = v,
                    Change::Mute(m) => r.muted = Some(m),
                }
            }
            self.writes.push((id.clone(), change, commit));
            Ok(())
        }
        fn read(&mut self, id: &ControlId) -> Result<Reading, ControlError> {
            self.values.get(id).copied().ok_or(ControlError::TargetGone)
        }
    }

    fn edit(id: ControlId, change: Change, commit: bool, seq: u64) -> Edit {
        Edit {
            id,
            change,
            commit,
            seq,
        }
    }
    fn ep(s: &str) -> ControlId {
        ControlId::Endpoint(s.into())
    }

    #[test]
    fn a_fast_drag_becomes_one_write() {
        let mut all: Vec<_> = (5..15)
            .map(|v| {
                edit(
                    ControlId::PointerSpeed,
                    Change::Value(v),
                    false,
                    u64::from(v),
                )
            })
            .collect();
        all.push(edit(ControlId::PointerSpeed, Change::Value(14), true, 99));
        let kept = coalesce(all);
        assert_eq!(
            kept,
            [edit(ControlId::PointerSpeed, Change::Value(14), true, 99)]
        );
    }

    #[test]
    fn a_later_preview_never_swallows_a_commit() {
        let kept = coalesce(vec![
            edit(ControlId::PointerSpeed, Change::Value(8), true, 1),
            edit(ControlId::PointerSpeed, Change::Value(9), false, 2),
        ]);
        assert_eq!(kept.len(), 2);
    }

    #[test]
    fn endpoints_and_mute_are_coalesced_separately() {
        let kept = coalesce(vec![
            edit(ep("a"), Change::Value(1), false, 1),
            edit(ep("b"), Change::Value(2), false, 2),
            edit(ep("a"), Change::Mute(true), true, 3),
            edit(ep("a"), Change::Value(3), true, 4),
        ]);
        let seqs: Vec<_> = kept.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, [2, 3, 4]);
    }

    #[test]
    fn a_disconnected_headset_never_redirects_to_speakers() {
        let mut win = Fake::with(ep("speakers"), 30, Some(false));
        let out = apply(&mut win, &edit(ep("headset"), Change::Value(95), true, 1));
        assert_eq!(out.error, Some(ControlError::TargetGone));
        assert!(win.writes.is_empty());
        assert_eq!(win.values[&ep("speakers")].value, 30);
    }

    #[test]
    fn volume_changes_leave_mute_alone() {
        let mut win = Fake::with(ep("a"), 30, Some(true));
        let out = apply(&mut win, &edit(ep("a"), Change::Value(60), true, 1));
        assert_eq!(
            out,
            Outcome {
                reading: Some(Reading {
                    value: 60,
                    muted: Some(true)
                }),
                error: None
            }
        );
    }

    #[test]
    fn a_refused_write_reports_the_real_value() {
        let mut win = Fake::with(ControlId::PointerSpeed, 10, None);
        win.refuse = true;
        let out = apply(
            &mut win,
            &edit(ControlId::PointerSpeed, Change::Value(14), true, 1),
        );
        assert_eq!(out.reading.unwrap().value, 10);
        assert!(matches!(out.error, Some(ControlError::Os(_))));
    }

    #[test]
    fn a_silently_ignored_write_is_reported() {
        let mut win = Fake::with(ControlId::PointerSpeed, 10, None);
        win.ignore = true;
        let out = apply(
            &mut win,
            &edit(ControlId::PointerSpeed, Change::Value(14), true, 1),
        );
        assert_eq!(out.error, Some(ControlError::NotApplied));
    }

    #[test]
    fn a_drag_is_one_undo_step() {
        let mut h = SpeedHistory::default();
        h.preview(10);
        h.preview(11);
        h.preview(12);
        assert_eq!(h.can_undo(), None);
        h.commit(13, 13);
        assert_eq!(h.take_undo(), Some(10));
        assert_eq!(h.take_undo(), None);
    }

    #[test]
    fn undo_covers_presets_and_ignores_no_ops() {
        let mut h = SpeedHistory::default();
        h.commit(10, 14);
        h.commit(14, 14);
        assert_eq!(h.can_undo(), Some(10));
        h.preview(14);
        h.commit(9, 14); // dragged away and back
        assert_eq!(h.can_undo(), Some(10));
        h.forget();
        assert_eq!(h.can_undo(), None);
    }
}
