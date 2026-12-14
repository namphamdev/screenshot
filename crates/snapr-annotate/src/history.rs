use crate::{Document, Snapshot};

/// Undo and redo over [`Snapshot`]s. Call [`History::record`] before each change.
#[derive(Default, Debug)]
pub struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}

const LIMIT: usize = 200;

impl History {
    pub fn record(&mut self, doc: &Document) {
        let snap = doc.snapshot();
        if self.undo.last() == Some(&snap) { return; }
        self.undo.push(snap);
        if self.undo.len() > LIMIT { self.undo.remove(0); }
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool { !self.undo.is_empty() }
    pub fn can_redo(&self) -> bool { !self.redo.is_empty() }

    pub fn undo(&mut self, doc: &mut Document) -> bool {
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(doc.snapshot());
        doc.restore(prev);
        true
    }

    pub fn redo(&mut self, doc: &mut Document) -> bool {
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(doc.snapshot());
        doc.restore(next);
        true
    }
}
