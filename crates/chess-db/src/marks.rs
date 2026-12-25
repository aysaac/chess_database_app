//! Marks on games (DB-11), in `games.marks`: the user's own colours and
//! flags in the game list.
//!
//! A game has one colour or none, and any of the flags ([`Mark`]). What a
//! colour means is up to the user. Medals (GAME-11) say what a game is known
//! for and go with it everywhere; marks are the user's bookkeeping in this
//! database, so a PGN export leaves them out. Copying a game to another
//! database takes them along.
//!
//! They're kept by permanent id in a [`UidTable`], as medals are: edits,
//! deletion and compactions don't touch them.

use crate::uid_table::{TableValue, UidTable};

pub(crate) const MARKS_FILE: &str = "games.marks";

/// `games.marks`, read.
pub(crate) type GameMarks = UidTable<Marks>;

impl TableValue for Marks {
    const MAGIC: &'static [u8; 8] = b"CHDBMRK1";
    const WHAT: &'static str = "marks";

    fn bits(self) -> u16 {
        self.0
    }

    /// Only a damaged entry has two colours or a bit no mark has (a new mark
    /// needs a new version of the file): the first colour counts, the bit
    /// doesn't.
    fn from_bits(bits: u16) -> Marks {
        Marks(bits & Marks::EVERY.0).with_one_color()
    }
}

/// A mark; its discriminant is its bit in [`Marks`]: part of the file format.
/// The colours come first, in the order the list sorts by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Mark {
    Red = 0,
    Orange = 1,
    Yellow = 2,
    Green = 3,
    Blue = 4,
    Purple = 5,
    Favourite = 8,
    ToDo = 9,
    Checked = 10,
}

impl Mark {
    pub const ALL: [Mark; 9] = [
        Mark::Red,
        Mark::Orange,
        Mark::Yellow,
        Mark::Green,
        Mark::Blue,
        Mark::Purple,
        Mark::Favourite,
        Mark::ToDo,
        Mark::Checked,
    ];

    /// Its name, as shown.
    pub fn name(self) -> &'static str {
        match self {
            Mark::Red => "Red",
            Mark::Orange => "Orange",
            Mark::Yellow => "Yellow",
            Mark::Green => "Green",
            Mark::Blue => "Blue",
            Mark::Purple => "Purple",
            Mark::Favourite => "Favourite",
            Mark::ToDo => "To do",
            Mark::Checked => "Checked",
        }
    }

    pub fn is_color(self) -> bool {
        (self as u8) < 8
    }
}

/// A set of marks: bit `m as u8` for each. A game's has one colour at most;
/// a search's ([`HeaderQuery::marks`](crate::HeaderQuery)) any number.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Marks(u16);

impl Marks {
    pub const NONE: Marks = Marks(0);
    pub const COLORS: Marks = Marks(0b11_1111);
    pub const EVERY: Marks = Marks(0b111 << 8 | Marks::COLORS.0);

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn contains(self, mark: Mark) -> bool {
        self.0 & (1 << mark as u8) != 0
    }

    /// Whether the two sets share a mark.
    pub fn intersects(self, other: Marks) -> bool {
        self.0 & other.0 != 0
    }

    pub fn iter(self) -> impl Iterator<Item = Mark> {
        Mark::ALL.into_iter().filter(move |&m| self.contains(m))
    }

    /// A game's marks once `remove` are taken and `add` given: a colour
    /// given replaces the one it had (of several, the first is given).
    pub fn changed(self, add: Marks, remove: Marks) -> Marks {
        let add = add.with_one_color();
        let mut kept = self.0 & !remove.0;
        if add.intersects(Marks::COLORS) {
            kept &= !Marks::COLORS.0;
        }
        Marks(kept | add.0)
    }

    fn with_one_color(self) -> Marks {
        let colors = self.0 & Marks::COLORS.0;
        // Its lowest bit alone.
        Marks(self.0 & !Marks::COLORS.0 | colors & colors.wrapping_neg())
    }

    /// Where a game with these marks comes in the list sorted by them,
    /// `(unmarked, value)`: by colour in their order, then those with only
    /// flags; within a colour favourites first, then to do, then checked.
    pub(crate) fn sort_value(self) -> (bool, u64) {
        let color = u64::from((self.0 & Marks::COLORS.0 | 1 << 6).trailing_zeros());
        let flag = |mark, weight| if self.contains(mark) { 0 } else { weight };
        let flags = flag(Mark::Favourite, 4) + flag(Mark::ToDo, 2) + flag(Mark::Checked, 1);
        (self.is_empty(), color << 3 | flags)
    }
}

impl From<Mark> for Marks {
    fn from(mark: Mark) -> Marks {
        Marks(1 << mark as u8)
    }
}

impl FromIterator<Mark> for Marks {
    fn from_iter<I: IntoIterator<Item = Mark>>(iter: I) -> Marks {
        Marks(iter.into_iter().fold(0, |bits, m| bits | Marks::from(m).0))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::uid::mint;

    fn set(marks: &[Mark]) -> Marks {
        marks.iter().copied().collect()
    }

    /// Files hold them: a change needs a new version of `games.marks`.
    #[test]
    fn the_bits_stay() {
        let bits: Vec<u16> = Mark::ALL.into_iter().map(|m| Marks::from(m).bits()).collect();
        assert_eq!(bits, [1, 2, 4, 8, 16, 32, 256, 512, 1024]);
        assert_eq!(set(&Mark::ALL), Marks::EVERY);
        assert_eq!(Mark::ALL.into_iter().filter(|m| m.is_color()).collect::<Marks>(), Marks::COLORS);
    }

    #[test]
    fn a_game_has_one_color() {
        use Mark::*;
        let red = set(&[Red, Favourite]);
        assert_eq!(red.changed(Blue.into(), Marks::NONE), set(&[Blue, Favourite]));
        assert_eq!(red.changed(ToDo.into(), Marks::NONE), set(&[Red, Favourite, ToDo]));
        assert_eq!(red.changed(Marks::NONE, Marks::COLORS), Favourite.into());
        assert_eq!(red.changed(set(&[Green, Purple]), Marks::NONE), set(&[Green, Favourite]));
        assert_eq!(red.changed(Marks::NONE, Marks::EVERY), Marks::NONE);
        // Damaged bits.
        assert_eq!(Marks::from_bits(u16::MAX), set(&[Red, Favourite, ToDo, Checked]));
        assert_eq!(Marks::from_bits(0b1100_0000), Marks::NONE);
    }

    #[test]
    fn sorted_by_color_then_flags() {
        use Mark::*;
        let order = [
            set(&[Red, Favourite]),
            set(&[Red, Checked]),
            set(&[Red]),
            set(&[Purple]),
            set(&[Favourite, ToDo]),
            set(&[Favourite]),
            set(&[ToDo]),
            set(&[Checked]),
            Marks::NONE,
        ];
        assert!(order.windows(2).all(|w| w[0].sort_value() < w[1].sort_value()), "{order:?}");
    }

    proptest! {
        #[test]
        fn changes_keep_one_color_and_go_through_the_file(
            changes in prop::collection::vec((0usize..4, any::<u16>(), any::<u16>()), 1..12)
        ) {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(MARKS_FILE);
            let uids = mint(4).unwrap();
            let mut table = GameMarks::open(&path);
            for (g, add, remove) in changes {
                let (add, remove) = (Marks(add & Marks::EVERY.0), Marks(remove & Marks::EVERY.0));
                let new = table.get(uids[g]).changed(add, remove);
                prop_assert!((new.bits() & Marks::COLORS.0).count_ones() <= 1);
                table.commit(&[(uids[g], new)]).unwrap();
                let read = GameMarks::open(&path);
                prop_assert!(uids.iter().all(|&u| read.get(u) == table.get(u)));
                prop_assert_eq!(read.get(uids[g]), new);
            }
        }
    }
}
