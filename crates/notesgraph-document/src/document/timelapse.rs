use std::{
    io,
    time::{Duration, Instant},
};

use super::{
    Board, CanvasId, Document,
    history::{EditHistory, INITIAL_REVISION, RevisionId},
};

pub struct Timelapse {
    document: Document,
    history: EditHistory,
    canvas: CanvasId,
    branch: Vec<RevisionId>,
    position: usize,
    current_step: usize,
    steps: Vec<Step>,
}

struct Step {
    position: usize,
    timestamp_ms: Option<u64>,
}

impl Timelapse {
    pub fn new(document: &Document, history: &EditHistory) -> Self {
        let canvas = document.active_id();
        let mut branch = Vec::new();
        let mut steps = Vec::new();
        let mut position = 0;
        let mut current_step = 0;
        for (id, changed_canvas, timestamp_ms) in history.timelapse_branch() {
            if id == INITIAL_REVISION || changed_canvas == canvas {
                steps.push(Step {
                    position: branch.len(),
                    timestamp_ms,
                });
            }
            if id == history.current() {
                position = branch.len();
                current_step = steps.len() - 1;
            }
            branch.push(id);
        }
        Self {
            document: document.snapshot(),
            history: history.clone(),
            canvas,
            branch,
            position,
            current_step,
            steps,
        }
    }

    pub fn last_step(&self) -> usize {
        self.steps.len() - 1
    }

    pub fn current_step(&self) -> usize {
        self.current_step
    }

    /// Returns the timeline steps that bracket the creation of selected items.
    pub fn item_creation_range(
        &self,
        indices: impl IntoIterator<Item = usize>,
    ) -> Option<(usize, usize)> {
        let indices = indices.into_iter().collect::<Vec<_>>();
        if indices.is_empty() {
            return None;
        }
        let creations = self.history.item_creation_revisions(
            &self.document,
            self.canvas,
            indices.iter().copied(),
        );
        let mut steps = indices.into_iter().map(|index| {
            creations
                .get(&index)
                .and_then(|(revision, _)| {
                    self.steps
                        .iter()
                        .position(|step| self.branch[step.position] == *revision)
                })
                .unwrap_or(self.current_step)
        });
        let first = steps.next()?;
        Some(steps.fold((first, first), |(start, end), step| {
            (start.min(step), end.max(step))
        }))
    }

    pub fn description(&self, step: usize) -> (&str, Option<u64>) {
        let Step {
            position,
            timestamp_ms,
        } = self.steps[step];
        let revision = self.branch[position];
        let title = self
            .history
            .custom_name(revision)
            .unwrap_or_else(|| self.history.describe(revision).0);
        (title, timestamp_ms)
    }

    pub fn seek(&mut self, step: usize, budget: Duration) -> io::Result<bool> {
        let started = Instant::now();
        let target = self.steps[step].position;
        while self.position != target {
            let (next, moved) = if self.position < target {
                (self.position + 1, self.history.redo(&mut self.document))
            } else {
                (self.position - 1, self.history.undo(&mut self.document))
            };
            if !moved || self.history.current() != self.branch[next] {
                return Err(io::Error::other("Impossible de rejouer cette révision."));
            }
            self.position = next;
            if started.elapsed() >= budget {
                break;
            }
        }
        Ok(self.position == target)
    }

    pub fn board(&mut self) -> Option<&mut Board> {
        self.document.boards.get_mut(&self.canvas)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        board::{
            coordinates::WorldPoint,
            items::{Item, NoteKind, TextNote},
        },
        document::history::LinkDestination,
    };

    #[test]
    fn replay_follows_the_preferred_branch_on_the_active_canvas_and_preserves_dates() {
        let mut document = Document::default();
        let mut history = EditHistory::default();
        let note = |text| Item::Note(TextNote::new(WorldPoint::ZERO, text, NoteKind::Text));
        history.put_item(&mut document, None, note("Tableau principal".into()));
        history
            .put_link(
                &mut document,
                None,
                WorldPoint::ZERO,
                Default::default(),
                "Cours".into(),
                LinkDestination::New("Cours".into()),
            )
            .unwrap();
        let child = document.choices().last().unwrap().id;
        document.activate(child).unwrap();
        let first = note("Première note".into());
        let second = note("Deuxième note".into());
        history.put_item(&mut document, None, first.clone());
        history.put_item(&mut document, None, note("Branche parallèle".into()));
        assert!(history.undo(&mut document));
        history.put_item(&mut document, None, second.clone());
        assert!(history.undo(&mut document));

        let mut timeline = Timelapse::new(&document, &history);
        assert_eq!(timeline.last_step(), 2);
        assert_eq!(timeline.current_step(), 1);
        assert!(timeline.seek(0, Duration::MAX).unwrap());
        assert!(timeline.board().is_none());
        assert!(timeline.seek(2, Duration::MAX).unwrap());
        assert!(timeline.board().unwrap().items() == [first.clone(), second]);
        assert!(document.active().items() == [first]);
        let (_, timestamp) = timeline.description(2);
        assert!(timestamp.is_some());

        let mut saved = serde_json::to_value(document.with_history(Some(&history))).unwrap();
        let mut loaded = Document::read(saved.to_string().as_bytes()).unwrap();
        let loaded_history = loaded.take_history();
        assert_eq!(
            Timelapse::new(&loaded, &loaded_history).description(2).1,
            timestamp
        );

        for revision in saved["history"]["revisions"].as_array_mut().unwrap() {
            revision.as_object_mut().unwrap().remove("timestamp_ms");
        }
        let mut legacy = Document::read(saved.to_string().as_bytes()).unwrap();
        let legacy_history = legacy.take_history();
        assert!(
            Timelapse::new(&legacy, &legacy_history)
                .description(2)
                .1
                .is_none()
        );
    }
}
