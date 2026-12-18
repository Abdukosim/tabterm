//! Groups of tabs in the tab bar: a coloured label with a name, followed by
//! the tabs of the group. The label folds the group away and opens it again,
//! and tabs are dragged into a group and out of it.

use eframe::egui::Color32;

/// A group of tabs. Its tabs always stand side by side.
#[derive(Clone, Debug, PartialEq)]
pub struct TabGroup {
    pub id: u64,
    pub name: String,
    pub color: Color32,
    /// Its tabs are hidden behind the label.
    pub collapsed: bool,
    /// Made by "Group Tabs" for the tabs of a Session Manager group.
    pub folder: Option<String>,
}

/// What can be done to tab groups.
#[derive(Clone, Debug, PartialEq)]
pub enum GroupCmd {
    /// A new group with these tabs.
    New(Vec<u64>),
    /// A tab joins a group (at its end).
    Add(u64, u64),
    /// A tab leaves its group.
    Remove(u64),
    /// The group goes; its tabs stay open.
    Ungroup(u64),
    /// Fold or unfold a group.
    Toggle(u64),
    /// While tabs are being picked for a group: a clicked tab goes into it,
    /// or out of it again.
    Pick(u64),
    /// Picking is over: the group folds away.
    DonePicking,
    /// Ask for the name and colour of a group.
    Edit(u64),
    SetColor(u64, Color32),
    /// A tab was dragged: where it goes, and into which group (`None`: into
    /// none).
    Move {
        tab: u64,
        before: Before,
        group: Option<u64>,
    },
}

/// Where a dragged tab is put.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Before {
    /// Before this tab.
    Tab(u64),
    /// Before the first tab of this group.
    Group(u64),
    End,
}

/// An entry of the tab bar, as far as dragging is concerned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slot {
    /// The label of a group.
    Label(u64),
    /// A tab: its id and its group.
    Tab(u64, Option<u64>),
}

impl Slot {
    fn group(self) -> Option<u64> {
        match self {
            Slot::Label(g) => Some(g),
            Slot::Tab(_, g) => g,
        }
    }
}

/// The order in which tabs stand once the tabs of each group are put side by
/// side, where the first of them stands. Gives the old positions.
pub fn grouped_order(groups: &[Option<u64>]) -> Vec<usize> {
    let mut out = Vec::with_capacity(groups.len());
    let mut done: Vec<u64> = Vec::new();
    for (i, group) in groups.iter().enumerate() {
        match group {
            None => out.push(i),
            Some(g) if !done.contains(g) => {
                done.push(*g);
                out.extend((i..groups.len()).filter(|&j| groups[j] == Some(*g)));
            }
            Some(_) => {}
        }
    }
    out
}

/// Where a dragged tab lands when it is let go in gap `gap` of the shown
/// entries (gap 0 is before the first, `slots.len()` after the last): the
/// tab it goes before and the group it ends up in.
///
/// Between two tabs of a group, or right after the label, it joins the
/// group; right after the last tab of a group it stays in it only if it was
/// already there. Anywhere else it belongs to no group.
pub fn drop_target(slots: &[Slot], dragged: u64, gap: usize) -> (Before, Option<u64>) {
    let own = slots.iter().find_map(|s| match s {
        Slot::Tab(id, g) if *id == dragged => Some(*g),
        _ => None,
    });
    let own = own.flatten();
    let gap = gap.min(slots.len());
    // The dragged tab itself does not count as a neighbour.
    let left = slots[..gap]
        .iter()
        .rev()
        .find(|s| !matches!(s, Slot::Tab(id, _) if *id == dragged))
        .copied();
    let rest: Vec<Slot> = slots[gap..]
        .iter()
        .filter(|s| !matches!(s, Slot::Tab(id, _) if *id == dragged))
        .copied()
        .collect();
    let right = rest.first().copied();
    let group = match (left.and_then(Slot::group), right) {
        (Some(g), Some(Slot::Tab(_, Some(r)))) if r == g => Some(g),
        (Some(g), _) if matches!(left, Some(Slot::Label(_))) => Some(g),
        (Some(g), _) if own == Some(g) => Some(g),
        _ => None,
    };
    // A label stands for the first tab of its group, even a hidden one.
    let before = match right {
        Some(Slot::Tab(id, _)) => Before::Tab(id),
        Some(Slot::Label(g)) => Before::Group(g),
        None => Before::End,
    };
    (before, group)
}

/// The name of a new group: "Group 1", "Group 2", … whichever is free.
pub fn next_name(groups: &[TabGroup], word: &str) -> String {
    (1..)
        .map(|n| format!("{word} {n}"))
        .find(|name| groups.iter().all(|g| &g.name != name))
        .unwrap_or_default()
}

/// A colour for a new group: the first of the palette no group has yet.
pub fn next_color(groups: &[TabGroup]) -> Color32 {
    let palette = crate::icons::COLORS;
    palette
        .iter()
        .map(|(_, c)| *c)
        .find(|c| groups.iter().all(|g| g.color != *c))
        .unwrap_or(palette[groups.len() % palette.len()].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_are_put_together() {
        let order = grouped_order(&[None, Some(1), None, Some(2), Some(1), Some(2)]);
        assert_eq!(order, vec![0, 1, 4, 2, 3, 5]);
        assert_eq!(grouped_order(&[None, None]), vec![0, 1]);
    }

    // Label of group 7, tabs 1 and 2 in it, then tab 3 alone.
    const BAR: [Slot; 4] = [
        Slot::Label(7),
        Slot::Tab(1, Some(7)),
        Slot::Tab(2, Some(7)),
        Slot::Tab(3, None),
    ];

    #[test]
    fn between_tabs_of_a_group_joins_it() {
        assert_eq!(drop_target(&BAR, 3, 2), (Before::Tab(2), Some(7)));
        // Right after the label.
        assert_eq!(drop_target(&BAR, 3, 1), (Before::Tab(1), Some(7)));
    }

    #[test]
    fn before_the_label_is_outside() {
        assert_eq!(drop_target(&BAR, 3, 0), (Before::Group(7), None));
    }

    #[test]
    fn after_the_last_tab_keeps_only_members() {
        // Tab 3 dropped where it is: it stays alone.
        assert_eq!(drop_target(&BAR, 3, 3), (Before::End, None));
        assert_eq!(drop_target(&BAR, 3, 4), (Before::End, None));
        // Tab 1 dropped after tab 2: it stays in the group.
        assert_eq!(drop_target(&BAR, 1, 3), (Before::Tab(3), Some(7)));
        // Tab 2 dragged to the very end leaves the group.
        assert_eq!(drop_target(&BAR, 2, 4), (Before::End, None));
    }

    #[test]
    fn names_are_not_repeated() {
        let group = |name: &str| TabGroup {
            id: 1,
            name: name.into(),
            color: Color32::RED,
            collapsed: false,
            folder: None,
        };
        assert_eq!(next_name(&[], "Group"), "Group 1");
        assert_eq!(
            next_name(&[group("Group 1"), group("Group 3")], "Group"),
            "Group 2"
        );
    }

    #[test]
    fn colors_are_not_repeated() {
        let first = next_color(&[]);
        let group = TabGroup {
            id: 1,
            name: String::new(),
            color: first,
            collapsed: false,
            folder: None,
        };
        assert_ne!(next_color(&[group]), first);
    }
}
