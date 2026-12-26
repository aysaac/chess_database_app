//! What the online trees (OPEN-02) keep: the one [`Explorer`] every window
//! asks through (its answers, its turn, its wait after a 429), and which
//! lookup each window still wants.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use chess_net::Client;
use chess_net::explorer::Explorer;

/// What a window looks up; each replaces only its own kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Wanted {
    Tree,
    /// A game for the mini board.
    Line,
    /// A game to open.
    Open,
}

#[derive(Default)]
pub struct OnlineTrees {
    explorer: OnceLock<Explorer>,
    /// The number of the last lookup, by window and kind.
    latest: Mutex<HashMap<(String, Wanted), u64>>,
}

impl OnlineTrees {
    pub fn explorer(&self, client: &Client) -> &Explorer {
        self.explorer.get_or_init(|| Explorer::new(client))
    }

    /// Starts a lookup of `window`, which gives up the one before.
    pub fn start(&self, window: &str, what: Wanted) -> u64 {
        let mut latest = self.latest.lock().expect("explorer lookups");
        let n = latest.entry((window.to_owned(), what)).or_default();
        *n += 1;
        *n
    }

    /// Whether another lookup (or a stop) of `window` came after `run`.
    pub fn superseded(&self, window: &str, what: Wanted, run: u64) -> bool {
        let latest = self.latest.lock().expect("explorer lookups");
        latest.get(&(window.to_owned(), what)) != Some(&run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_gives_up_only_its_own_lookups() {
        let trees = OnlineTrees::default();
        let a = trees.start("a", Wanted::Tree);
        trees.start("b", Wanted::Tree);
        trees.start("a", Wanted::Line);
        assert!(!trees.superseded("a", Wanted::Tree, a));
        let again = trees.start("a", Wanted::Tree);
        assert!(trees.superseded("a", Wanted::Tree, a));
        assert!(!trees.superseded("a", Wanted::Tree, again));
    }
}
