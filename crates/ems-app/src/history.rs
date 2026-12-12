//! Historie změn (undo/redo) jako snímky stavu.

/// Maximální počet uchovaných kroků zpět.
pub const HISTORY_CAP: usize = 100;

#[derive(Debug)]
pub struct History<T> {
    undo: Vec<T>,
    redo: Vec<T>,
    cap: usize,
}

impl<T> History<T> {
    pub fn new() -> Self {
        Self::with_cap(HISTORY_CAP)
    }

    pub fn with_cap(cap: usize) -> Self {
        Self { undo: Vec::new(), redo: Vec::new(), cap: cap.max(1) }
    }

    fn push_undo(&mut self, state: T) {
        self.undo.push(state);
        if self.undo.len() > self.cap {
            self.undo.remove(0);
        }
    }

    /// Uloží stav PŘED změnou. Maže redo.
    pub fn push(&mut self, before: T) {
        self.push_undo(before);
        self.redo.clear();
    }

    /// Vrátí předchozí stav; `current` jde do redo.
    pub fn undo(&mut self, current: T) -> Option<T> {
        let prev = self.undo.pop()?;
        self.redo.push(current);
        Some(prev)
    }

    /// Vrátí následující stav; `current` jde do undo.
    pub fn redo(&mut self, current: T) -> Option<T> {
        let next = self.redo.pop()?;
        self.push_undo(current);
        Some(next)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_roundtrip() {
        let mut h = History::new();
        let mut state = 1;
        h.push(state);
        state = 2;
        h.push(state);
        state = 3;
        state = h.undo(state).unwrap();
        assert_eq!(state, 2);
        state = h.undo(state).unwrap();
        assert_eq!(state, 1);
        assert!(h.undo(state).is_none());
        state = h.redo(state).unwrap();
        assert_eq!(state, 2);
        state = h.redo(state).unwrap();
        assert_eq!(state, 3);
        assert!(h.redo(state).is_none());
    }

    #[test]
    fn push_clears_redo() {
        let mut h = History::new();
        h.push(1);
        let s = h.undo(2).unwrap();
        assert!(h.can_redo());
        h.push(s);
        assert!(!h.can_redo());
        assert!(h.can_undo());
    }

    #[test]
    fn cap_drops_oldest() {
        let mut h = History::with_cap(3);
        for i in 0..10 {
            h.push(i);
        }
        let mut cur = 10;
        let mut seen = vec![];
        while let Some(p) = h.undo(cur) {
            seen.push(p);
            cur = p;
        }
        assert_eq!(seen, vec![9, 8, 7]);
    }

    #[test]
    fn default_cap_is_100() {
        let mut h = History::new();
        for i in 0..250 {
            h.push(i);
        }
        let mut n = 0;
        let mut cur = 250;
        while let Some(p) = h.undo(cur) {
            cur = p;
            n += 1;
        }
        assert_eq!(n, HISTORY_CAP);
    }

    #[test]
    fn clear_empties() {
        let mut h = History::new();
        h.push(1);
        h.clear();
        assert!(!h.can_undo() && !h.can_redo());
    }
}
