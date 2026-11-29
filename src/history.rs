#[derive(Debug, Clone, PartialEq)]
pub struct GlobalJump {
    pub state_key: String,
    pub page: usize,
    pub norm_y: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    pub from: GlobalJump,
    pub to_identity: String,
    pub to_local_depth: usize,
}

pub const MAX_GLOBAL_HISTORY: usize = 64;

#[derive(Default, Debug)]
pub struct GlobalHistory {
    entries: Vec<HistoryEntry>,
}

impl GlobalHistory {
    pub fn push(&mut self, e: HistoryEntry) {
        if self.entries.len() >= MAX_GLOBAL_HISTORY {
            let overflow = self.entries.len() + 1 - MAX_GLOBAL_HISTORY;
            self.entries.drain(..overflow);
        }
        self.entries.push(e);
    }

    pub fn last(&self) -> Option<&HistoryEntry> {
        self.entries.last()
    }

    pub fn pop(&mut self) -> Option<HistoryEntry> {
        self.entries.pop()
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn prune_closed(&mut self, closed_state_key: &str, closed_identity: &str) {
        self.entries.retain(|entry| {
            entry.to_identity != closed_identity && entry.from.state_key != closed_state_key
        });
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum BackAction {
    Local,
    CrossDoc,
    None,
}

pub fn decide_back(
    current_identity: &str,
    local_depth: usize,
    top: Option<&HistoryEntry>,
) -> BackAction {
    if let Some(top) = top
        && top.to_identity == current_identity
        && local_depth <= top.to_local_depth
    {
        return BackAction::CrossDoc;
    }

    if local_depth > 0 {
        BackAction::Local
    } else {
        BackAction::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jump(state_key: &str, page: usize, norm_y: f32) -> GlobalJump {
        GlobalJump {
            state_key: state_key.to_string(),
            page,
            norm_y,
        }
    }

    fn entry(from: &str, to_identity: &str, to_local_depth: usize) -> HistoryEntry {
        HistoryEntry {
            from: jump(from, 3, 0.42),
            to_identity: to_identity.to_string(),
            to_local_depth,
        }
    }

    #[test]
    fn push_pop_tracks_top_entry() {
        let mut history = GlobalHistory::default();
        assert!(history.is_empty());
        assert_eq!(history.len(), 0);
        assert!(history.last().is_none());
        assert!(history.pop().is_none());

        let first = entry("attention", "bahdanau", 0);
        history.push(first.clone());
        assert_eq!(history.len(), 1);
        assert_eq!(history.last(), Some(&first));

        let second = entry("bahdanau", "transformer", 2);
        history.push(second.clone());
        assert_eq!(history.len(), 2);
        assert_eq!(history.last(), Some(&second));

        assert_eq!(history.pop(), Some(second));
        assert_eq!(history.pop(), Some(first));
        assert!(history.pop().is_none());
    }

    #[test]
    fn back_from_jump_target_is_cross_doc() {
        let mut history = GlobalHistory::default();
        history.push(entry("attention", "bahdanau", 0));

        assert_eq!(
            decide_back("bahdanau", 0, history.last()),
            BackAction::CrossDoc
        );
        assert_eq!(
            decide_back("bahdanau", 1, history.last()),
            BackAction::Local
        );
        assert_eq!(
            decide_back("bahdanau", 7, history.last()),
            BackAction::Local
        );
        assert_eq!(
            decide_back("attention", 0, history.last()),
            BackAction::None
        );
        assert_eq!(
            decide_back("attention", 2, history.last()),
            BackAction::Local
        );
        assert_eq!(decide_back("bahdanau", 0, None), BackAction::None);
        assert_eq!(decide_back("bahdanau", 1, None), BackAction::Local);
    }

    #[test]
    fn back_after_local_navigation_then_returns_to_cross_doc() {
        let mut history = GlobalHistory::default();
        history.push(entry("attention", "bahdanau", 0));

        let mut local_depth = 0;
        assert_eq!(
            decide_back("bahdanau", local_depth, history.last()),
            BackAction::CrossDoc
        );

        local_depth += 1;
        assert_eq!(
            decide_back("bahdanau", local_depth, history.last()),
            BackAction::Local
        );

        local_depth -= 1;
        assert_eq!(
            decide_back("bahdanau", local_depth, history.last()),
            BackAction::CrossDoc
        );
    }

    #[test]
    fn stale_entry_never_crosses_into_another_doc() {
        let mut history = GlobalHistory::default();
        history.push(entry("attention", "bahdanau", 0));
        history.pop();

        history.push(entry("attention", "transformer", 4));
        assert_eq!(decide_back("bahdanau", 0, history.last()), BackAction::None);
        assert_eq!(
            decide_back("bahdanau", 3, history.last()),
            BackAction::Local
        );
        assert_eq!(
            decide_back("transformer", 4, history.last()),
            BackAction::CrossDoc
        );
        assert_eq!(
            decide_back("transformer", 5, history.last()),
            BackAction::Local
        );
    }

    #[test]
    fn history_caps_and_drops_oldest() {
        let mut history = GlobalHistory::default();
        for i in 0..(MAX_GLOBAL_HISTORY + 10) {
            history.push(entry(&format!("doc{i}"), &format!("next{i}"), 0));
        }

        assert_eq!(history.len(), MAX_GLOBAL_HISTORY);
        assert_eq!(
            history.last().map(|e| e.from.state_key.as_str()),
            Some("doc73")
        );
        assert_eq!(
            history.entries.first().map(|e| e.from.state_key.as_str()),
            Some("doc10")
        );

        for _ in 0..MAX_GLOBAL_HISTORY {
            assert!(history.pop().is_some());
        }
        assert!(history.is_empty());
    }

    #[test]
    fn prune_closed_keeps_the_back_path_to_the_previous_doc() {
        let mut history = GlobalHistory::default();
        history.push(entry("a", "b", 0));
        history.push(entry("b", "c", 0));

        assert_eq!(decide_back("c", 0, history.last()), BackAction::CrossDoc);

        history.prune_closed("c", "c");
        assert_eq!(history.len(), 1);
        assert_eq!(decide_back("c", 0, history.last()), BackAction::None);
        assert_eq!(decide_back("b", 0, history.last()), BackAction::CrossDoc);
        assert_eq!(
            history.pop().map(|entry| entry.from.state_key),
            Some("a".to_string())
        );
    }

    #[test]
    fn prune_closed_drops_entries_originating_from_the_closed_doc() {
        let mut history = GlobalHistory::default();
        history.push(entry("a", "b", 0));
        history.push(entry("c", "d", 0));

        history.prune_closed("c", "c");
        assert_eq!(history.len(), 1);
        assert_eq!(
            history.last().map(|entry| entry.from.state_key.as_str()),
            Some("a")
        );
    }
}
