//! What the folder tree has in common on Windows and on Linux. How each one reads a level is in `window/branches.rs` and in `linux/branches.rs`.

use crate::reader::fit;

/// How many folders fit in a level. The rest becomes a line saying how many there are, because nobody finds anything by scrolling through thousands of them.
pub const MOST: usize = 5000;
/// Up to how many folders per level are opened one by one to know whether there are others inside, and how many entries are looked at in each. Past that, it is assumed there are.
pub const PEEKS: usize = 300;
pub const GLANCE: usize = 2000;

/// A folder of one level of the tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Branch {
    pub name: String,
    /// Whether there are other folders inside it.
    pub opens: bool,
}

/// How much to scroll for a line going from `start` to `end` to fit in `room`. With no room for all of it, the start wins.
pub fn aside(start: i32, end: i32, room: i32) -> i32 {
    if start < 0 {
        start
    } else {
        (end - room).clamp(0, start)
    }
}

/// How much the tree and the file pane take, each on one side of the list. In a window too narrow for the three, the tree is the one that goes, because the chosen folder is still written in the search field.
pub fn share(
    room: i32,
    tree: Option<i32>,
    pane: Option<i32>,
    [tree_least, pane_least, list]: [i32; 3],
) -> [i32; 2] {
    let beside = if pane.is_some() { pane_least } else { 0 };
    let tree = tree.filter(|_| room >= tree_least + beside + list);
    let aside = if tree.is_some() { tree_least } else { 0 };
    let pane = pane.map_or(0, |wanted| fit(wanted, room - aside, pane_least, list));
    let tree = tree.map_or(0, |wanted| fit(wanted, room - pane, tree_least, list));
    [tree, pane]
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::design::*;

    const LEASTS: [i32; 3] = [TREE_LEAST, PANE_LEAST, LIST_LEAST];

    #[test]
    fn the_three_share_the_window_and_the_tree_leaves_first() {
        let sides = |room, tree, pane| share(room, tree, pane, LEASTS);
        assert_eq!(sides(1100, None, None), [0, 0]);
        assert_eq!(sides(1100, Some(240), None), [240, 0]);
        assert_eq!(sides(1100, Some(240), Some(320)), [240, 320]);
        assert_eq!(sides(1100, None, Some(900)), [0, 780]);
        // Whoever was pulled too far gives way, and the list keeps its minimum.
        assert_eq!(sides(1100, Some(900), None), [780, 0]);
        assert_eq!(sides(1100, Some(900), Some(320)), [460, 320]);
        assert_eq!(sides(1100, Some(240), Some(900)), [160, 620]);
        // In the smallest window the tree fits with the list, but not with both.
        let least = LEAST_SIZE.0;
        assert_eq!(sides(least, Some(240), None), [240, 0]);
        assert_eq!(sides(least, Some(240), Some(200)), [0, 200]);
        for room in least..2000 {
            for (tree, pane) in [(Some(240), None), (Some(700), Some(320)), (None, Some(500))] {
                let [left, right] = sides(room, tree, pane);
                assert!(
                    room - left - right >= LIST_LEAST,
                    "{room}: {left} e {right}"
                );
                assert!(left == 0 || left >= TREE_LEAST);
                assert!(right == 0 || right >= PANE_LEAST);
            }
        }
        const { assert!(TREE_WIDE >= TREE_LEAST && MOST_WIDE as i32 > TREE_WIDE) };
    }

    #[test]
    fn deep_line_scrolls_sideways_until_the_name_shows() {
        assert_eq!(aside(10, 100, 200), 0);
        assert_eq!(aside(150, 260, 200), 60);
        // The name does not fit whole, and its start is what matters.
        assert_eq!(aside(150, 900, 200), 150);
        // Back to a shallow line, which was left behind on the left.
        assert_eq!(aside(-90, 40, 200), -90);
        assert_eq!(aside(-90, 900, 200), -90);
    }
}
