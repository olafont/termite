//! How a window's panes share its space: a tree of splits. Each split divides its rectangle
//! in two, side by side or one above the other, at a ratio the user can drag.

use egui::{Rect, pos2};

pub type PaneId = u64;

/// The share of each split a zoomed pane's side gets (double-press Control).
pub const ZOOMED: f32 = 0.8;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Direction {
    /// The new pane goes to the right; the divider is vertical.
    Right,
    /// The new pane goes below; the divider is horizontal.
    Below,
}

#[derive(Debug, PartialEq)]
pub enum Node {
    Pane(PaneId),
    Split { direction: Direction, ratio: f32, first: Box<Node>, second: Box<Node> },
}

/// A divider between two parts of a split, to draw and drag.
pub struct Divider {
    /// Which split it belongs to: the turns (first = false, second = true) from the root.
    pub path: Vec<bool>,
    pub direction: Direction,
    /// The line between the two parts.
    pub line: Rect,
    /// The split's whole rectangle, to turn a drag into a ratio.
    pub area: Rect,
}

/// Width of the line between panes, in points.
pub const DIVIDER: f32 = 1.0;

impl Node {
    /// Splits pane `target` in two, `new` taking the second half. False if `target` isn't here.
    pub fn split(&mut self, target: PaneId, new: PaneId, direction: Direction) -> bool {
        match self {
            Node::Pane(id) if *id == target => {
                *self = Node::Split { direction, ratio: 0.5, first: Box::new(Node::Pane(target)), second: Box::new(Node::Pane(new)) };
                true
            }
            Node::Pane(_) => false,
            Node::Split { first, second, .. } => first.split(target, new, direction) || second.split(target, new, direction),
        }
    }

    /// Takes pane `target` out; its sibling takes the whole split. False if it is the last pane
    /// (or isn't here).
    pub fn remove(&mut self, target: PaneId) -> bool {
        let Node::Split { first, second, .. } = self else { return false };
        let keep = if **first == Node::Pane(target) {
            Some(std::mem::replace(second.as_mut(), Node::Pane(0)))
        } else if **second == Node::Pane(target) {
            Some(std::mem::replace(first.as_mut(), Node::Pane(0)))
        } else {
            None
        };
        match keep {
            Some(node) => {
                *self = node;
                true
            }
            None => first.remove(target) || second.remove(target),
        }
    }

    /// Every pane with its rectangle in `area`, and every divider.
    /// `zoomed`, if given, gets most of the room: every split on the way to it gives its side
    /// `ZOOMED` of the space, so the other panes stay visible, smaller.
    pub fn layout(&self, area: Rect, zoomed: Option<PaneId>, panes: &mut Vec<(PaneId, Rect)>, dividers: &mut Vec<Divider>, path: &mut Vec<bool>) {
        match self {
            Node::Pane(id) => panes.push((*id, area)),
            Node::Split { direction, ratio, first, second } => {
                let ratio = match zoomed {
                    Some(id) if first.panes().contains(&id) => ZOOMED,
                    Some(id) if second.panes().contains(&id) => 1.0 - ZOOMED,
                    _ => *ratio,
                };
                let (a, line, b) = cut(area, *direction, ratio);
                dividers.push(Divider { path: path.clone(), direction: *direction, line, area });
                path.push(false);
                first.layout(a, zoomed, panes, dividers, path);
                path.pop();
                path.push(true);
                second.layout(b, zoomed, panes, dividers, path);
                path.pop();
            }
        }
    }

    /// Sets the ratio of the split at `path`.
    pub fn set_ratio(&mut self, path: &[bool], new_ratio: f32) {
        if let Node::Split { ratio, first, second, .. } = self {
            match path.split_first() {
                None => *ratio = new_ratio.clamp(0.1, 0.9),
                Some((false, rest)) => first.set_ratio(rest, new_ratio),
                Some((true, rest)) => second.set_ratio(rest, new_ratio),
            }
        }
    }

    pub fn panes(&self) -> Vec<PaneId> {
        let mut found = Vec::new();
        self.collect(&mut found);
        found
    }

    fn collect(&self, found: &mut Vec<PaneId>) {
        match self {
            Node::Pane(id) => found.push(*id),
            Node::Split { first, second, .. } => {
                first.collect(found);
                second.collect(found);
            }
        }
    }
}

/// `area` cut at `ratio`: the first part, the divider line, the second part.
fn cut(area: Rect, direction: Direction, ratio: f32) -> (Rect, Rect, Rect) {
    match direction {
        Direction::Right => {
            let x = (area.left() + area.width() * ratio).round();
            (
                Rect::from_min_max(area.min, pos2(x, area.bottom())),
                Rect::from_min_max(pos2(x, area.top()), pos2(x + DIVIDER, area.bottom())),
                Rect::from_min_max(pos2(x + DIVIDER, area.top()), area.max),
            )
        }
        Direction::Below => {
            let y = (area.top() + area.height() * ratio).round();
            (
                Rect::from_min_max(area.min, pos2(area.right(), y)),
                Rect::from_min_max(pos2(area.left(), y), pos2(area.right(), y + DIVIDER)),
                Rect::from_min_max(pos2(area.left(), y + DIVIDER), area.max),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects(node: &Node) -> Vec<(PaneId, Rect)> {
        zoomed_rects(node, None)
    }

    fn zoomed_rects(node: &Node, zoomed: Option<PaneId>) -> Vec<(PaneId, Rect)> {
        let mut panes = Vec::new();
        node.layout(Rect::from_min_max(pos2(0.0, 0.0), pos2(201.0, 101.0)), zoomed, &mut panes, &mut Vec::new(), &mut Vec::new());
        panes
    }

    #[test]
    fn a_zoomed_pane_takes_most_of_the_room_and_the_others_stay_visible() {
        let mut tree = Node::Pane(1);
        tree.split(1, 2, Direction::Right);
        tree.split(2, 3, Direction::Below);
        let area = |panes: &[(PaneId, Rect)], id| panes.iter().find(|(pane, _)| *pane == id).unwrap().1.area();
        let zoomed = zoomed_rects(&tree, Some(3));
        assert!(area(&zoomed, 3) > 0.6 * 201.0 * 101.0, "most of the room");
        assert!(area(&zoomed, 1) > 0.0 && area(&zoomed, 2) > 0.0, "the others still show");
        // The split's own ratio is kept for when the zoom ends.
        assert_eq!(rects(&tree)[0].1.right(), 101.0);
    }

    #[test]
    fn splits_and_closes_panes() {
        let mut tree = Node::Pane(1);
        assert!(tree.split(1, 2, Direction::Right));
        assert!(tree.split(2, 3, Direction::Below));
        assert_eq!(tree.panes(), [1, 2, 3]);
        let panes = rects(&tree);
        assert_eq!(panes[0].1, Rect::from_min_max(pos2(0.0, 0.0), pos2(101.0, 101.0))); // left half
        assert_eq!(panes[1].1.top(), 0.0); // top right
        assert_eq!(panes[2].1.left(), 102.0); // bottom right, after the divider

        assert!(tree.remove(2));
        assert_eq!(tree.panes(), [1, 3]);
        assert_eq!(rects(&tree)[1].1, Rect::from_min_max(pos2(102.0, 0.0), pos2(201.0, 101.0)));
        assert!(tree.remove(1));
        assert_eq!(tree, Node::Pane(3));
        assert!(!tree.remove(3), "the last pane stays");
    }

    #[test]
    fn dragging_a_divider_changes_its_split() {
        let mut tree = Node::Pane(1);
        tree.split(1, 2, Direction::Right);
        tree.set_ratio(&[], 0.25);
        assert_eq!(rects(&tree)[0].1.right(), 50.0);
        tree.set_ratio(&[], 0.0);
        assert_eq!(rects(&tree)[0].1.right(), 20.0, "never thinner than a tenth");
    }
}
