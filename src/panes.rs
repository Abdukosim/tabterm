//! Several terminals in one tab, split like in tmux.

use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};

use crate::offer::Offer;
use crate::terminal::Terminal;
use crate::theme::Scheme;
use crate::view::{self, ViewState};

const GAP: f32 = 5.0;

pub struct Pane {
    pub id: u64,
    pub terminal: Result<Terminal, String>,
    pub view: ViewState,
    /// The saved password, while `ssh` may still ask for it.
    pub offer: Option<Offer>,
}

pub enum Node {
    Leaf(Box<Pane>),
    Split {
        /// Panes stand next to each other (tmux `%`), not on top of each other.
        side_by_side: bool,
        ratio: f32,
        a: Box<Node>,
        b: Box<Node>,
    },
    /// Only while the tree is being changed.
    Empty,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

pub struct Panes {
    pub root: Node,
    pub focus: u64,
    pub zoom: bool,
    next_id: u64,
    rects: Vec<(u64, Rect)>,
}

/// What happened while the panes were drawn.
#[derive(Default)]
pub struct Shown {
    /// Text that needs confirmation before it is pasted.
    pub confirm_paste: Option<String>,
    /// A command of the right-click menu.
    pub menu: Option<view::Menu>,
}

struct Frame<'a> {
    font_size: f32,
    scheme: &'a Scheme,
    focus: u64,
    grab: bool,
    blocked: bool,
    multi: bool,
    rects: Vec<(u64, Rect)>,
    clicked: Option<u64>,
    shown: Shown,
}

fn first_id(node: &Node) -> u64 {
    match node {
        Node::Leaf(p) => p.id,
        Node::Split { a, .. } => first_id(a),
        Node::Empty => 0,
    }
}

fn count(node: &Node) -> usize {
    match node {
        Node::Leaf(_) => 1,
        Node::Split { a, b, .. } => count(a) + count(b),
        Node::Empty => 0,
    }
}

fn each<'a>(node: &'a Node, f: &mut dyn FnMut(&'a Pane)) {
    match node {
        Node::Leaf(p) => f(p),
        Node::Split { a, b, .. } => {
            each(a, f);
            each(b, f);
        }
        Node::Empty => {}
    }
}

fn find_mut(node: &mut Node, id: u64) -> Option<&mut Pane> {
    match node {
        Node::Leaf(p) if p.id == id => Some(p),
        Node::Leaf(_) | Node::Empty => None,
        Node::Split { a, b, .. } => find_mut(a, id).or_else(|| find_mut(b, id)),
    }
}

fn split_at(node: &mut Node, id: u64, side_by_side: bool, new: &mut Option<Box<Pane>>) -> bool {
    match node {
        Node::Leaf(p) if p.id == id => {
            let Some(fresh) = new.take() else {
                return false;
            };
            let old = std::mem::replace(node, Node::Empty);
            *node = Node::Split {
                side_by_side,
                ratio: 0.5,
                a: Box::new(old),
                b: Box::new(Node::Leaf(fresh)),
            };
            true
        }
        Node::Split { a, b, .. } => {
            split_at(a, id, side_by_side, new) || split_at(b, id, side_by_side, new)
        }
        _ => false,
    }
}

/// Removes a leaf; its sibling takes the place of the parent.
fn remove(node: &mut Node, id: u64) -> bool {
    let Node::Split { a, b, .. } = node else {
        return false;
    };
    let is = |n: &Node| matches!(n, Node::Leaf(p) if p.id == id);
    if is(a) {
        let keep = std::mem::replace(&mut **b, Node::Empty);
        *node = keep;
        return true;
    }
    if is(b) {
        let keep = std::mem::replace(&mut **a, Node::Empty);
        *node = keep;
        return true;
    }
    remove(a, id) || remove(b, id)
}

impl Panes {
    pub fn new(mut first: Pane) -> Self {
        first.id = 1;
        Self {
            focus: 1,
            zoom: false,
            next_id: 2,
            rects: Vec::new(),
            root: Node::Leaf(Box::new(first)),
        }
    }

    pub fn len(&self) -> usize {
        count(&self.root)
    }

    pub fn any_running(&self) -> bool {
        let mut running = false;
        each(&self.root, &mut |p| {
            running |= p.terminal.as_ref().is_ok_and(Terminal::is_running);
        });
        running
    }

    pub fn focused(&self) -> Option<&Pane> {
        let mut found = None;
        each(&self.root, &mut |p| {
            if p.id == self.focus {
                found = Some(p);
            }
        });
        found
    }

    pub fn focused_mut(&mut self) -> Option<&mut Pane> {
        let id = self.focus;
        find_mut(&mut self.root, id)
    }

    pub fn split(&mut self, side_by_side: bool, mut pane: Pane) {
        pane.id = self.next_id;
        self.next_id += 1;
        let id = pane.id;
        let mut new = Some(Box::new(pane));
        if split_at(&mut self.root, self.focus, side_by_side, &mut new) {
            self.focus = id;
            self.zoom = false;
        }
    }

    /// Closes the focused pane. False when it is the only one.
    pub fn close_focused(&mut self) -> bool {
        if self.len() < 2 {
            return false;
        }
        let ids = self.order();
        let at = ids.iter().position(|i| *i == self.focus).unwrap_or(0);
        if remove(&mut self.root, self.focus) {
            let left = self.order();
            self.focus = ids
                .get(at.saturating_sub(1))
                .filter(|i| left.contains(i))
                .copied()
                .unwrap_or_else(|| first_id(&self.root));
            self.zoom = false;
        }
        true
    }

    fn order(&self) -> Vec<u64> {
        let mut ids = Vec::new();
        each(&self.root, &mut |p| ids.push(p.id));
        ids
    }

    pub fn next(&mut self) {
        let ids = self.order();
        if let Some(at) = ids.iter().position(|i| *i == self.focus) {
            self.focus = ids[(at + 1) % ids.len()];
        }
    }

    /// Moves to the nearest pane in a direction, by where they were drawn.
    pub fn go(&mut self, dir: Dir) {
        let Some(from) = self
            .rects
            .iter()
            .find(|(id, _)| *id == self.focus)
            .map(|(_, r)| r.center())
        else {
            return;
        };
        let best = self
            .rects
            .iter()
            .filter(|(id, _)| *id != self.focus)
            .filter_map(|(id, r)| {
                let d = r.center() - from;
                let (along, across) = match dir {
                    Dir::Left => (-d.x, d.y.abs()),
                    Dir::Right => (d.x, d.y.abs()),
                    Dir::Up => (-d.y, d.x.abs()),
                    Dir::Down => (d.y, d.x.abs()),
                };
                (along > 1.0).then_some((*id, along + 2.0 * across))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((id, _)) = best {
            self.focus = id;
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        font_size: f32,
        scheme: &Scheme,
        grab: bool,
        blocked: bool,
    ) -> Shown {
        let rect = ui.max_rect();
        let mut frame = Frame {
            font_size,
            scheme,
            focus: self.focus,
            grab,
            blocked,
            multi: self.len() > 1,
            rects: Vec::new(),
            clicked: None,
            shown: Shown::default(),
        };
        if self.zoom {
            if let Some(pane) = self.focused_mut() {
                leaf(ui, pane, rect, &mut frame);
            }
        } else {
            layout(&mut self.root, ui, rect, &mut frame);
        }
        if let Some(id) = frame.clicked {
            self.focus = id;
        }
        self.rects = frame.rects;
        frame.shown
    }
}

fn leaf(ui: &mut Ui, pane: &mut Pane, rect: Rect, frame: &mut Frame) {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    let focused = pane.id == frame.focus;
    match &mut pane.terminal {
        Ok(terminal) => {
            let output = child
                .push_id(("pane", pane.id), |ui| {
                    view::show(
                        ui,
                        terminal,
                        &mut pane.view,
                        frame.font_size,
                        frame.scheme,
                        frame.grab && focused,
                        frame.blocked,
                    )
                })
                .inner;
            if output.clicked {
                frame.clicked = Some(pane.id);
            }
            if let Some(text) = output.confirm_paste {
                frame.shown.confirm_paste = Some(text);
            }
            if output.menu.is_some() {
                frame.shown.menu = output.menu;
            }
        }
        Err(error) => {
            child
                .painter()
                .rect_filled(rect, 0.0, frame.scheme.background);
            child.colored_label(child.visuals().error_fg_color, error.as_str());
        }
    }
    if frame.multi && focused {
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            0.0,
            Stroke::new(1.5, ui.visuals().selection.bg_fill),
            egui::StrokeKind::Inside,
        );
    }
    frame.rects.push((pane.id, rect));
}

fn layout(node: &mut Node, ui: &mut Ui, rect: Rect, frame: &mut Frame) {
    match node {
        Node::Leaf(pane) => leaf(ui, pane, rect, frame),
        Node::Empty => {}
        Node::Split {
            side_by_side,
            ratio,
            a,
            b,
        } => {
            let total = if *side_by_side {
                rect.width()
            } else {
                rect.height()
            } - GAP;
            let first = (total * *ratio).round();
            let (ra, gap, rb) = if *side_by_side {
                let x = rect.min.x + first;
                (
                    Rect::from_min_max(rect.min, Pos2::new(x, rect.max.y)),
                    Rect::from_min_max(Pos2::new(x, rect.min.y), Pos2::new(x + GAP, rect.max.y)),
                    Rect::from_min_max(Pos2::new(x + GAP, rect.min.y), rect.max),
                )
            } else {
                let y = rect.min.y + first;
                (
                    Rect::from_min_max(rect.min, Pos2::new(rect.max.x, y)),
                    Rect::from_min_max(Pos2::new(rect.min.x, y), Pos2::new(rect.max.x, y + GAP)),
                    Rect::from_min_max(Pos2::new(rect.min.x, y + GAP), rect.max),
                )
            };
            layout(a, ui, ra, frame);
            layout(b, ui, rb, frame);
            let id = ui.scope_id().with(("pane divider", first_id(a)));
            let response = ui.interact(gap, id, Sense::drag());
            let response = response.on_hover_cursor(if *side_by_side {
                CursorIcon::ResizeHorizontal
            } else {
                CursorIcon::ResizeVertical
            });
            if response.dragged() {
                let delta = if *side_by_side {
                    response.drag_delta().x
                } else {
                    response.drag_delta().y
                };
                *ratio = (*ratio + delta / total.max(1.0)).clamp(0.1, 0.9);
            }
            let color = if response.hovered() || response.dragged() {
                ui.visuals().selection.bg_fill
            } else {
                Color32::from_gray(0x55)
            };
            let line = if *side_by_side {
                Rect::from_center_size(gap.center(), Vec2::new(1.0, gap.height()))
            } else {
                Rect::from_center_size(gap.center(), Vec2::new(gap.width(), 1.0))
            };
            ui.painter().rect_filled(gap, 0.0, frame.scheme.background);
            ui.painter().rect_filled(line, 0.0, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane() -> Pane {
        Pane {
            id: 0,
            terminal: Err("test".into()),
            view: ViewState::default(),
            offer: None,
        }
    }

    #[test]
    fn panes_are_split_and_closed() {
        let mut p = Panes::new(pane());
        assert_eq!(p.len(), 1);
        assert!(!p.close_focused());
        p.split(true, pane());
        p.split(false, pane());
        assert_eq!((p.len(), p.focus), (3, 3));
        assert!(p.close_focused());
        assert_eq!(p.len(), 2);
        assert!(p.order().contains(&p.focus));
        p.next();
        assert!(p.close_focused());
        assert_eq!(p.len(), 1);
        assert_eq!(p.focus, 1.max(first_id(&p.root)));
    }

    #[test]
    fn focus_follows_the_drawn_places() {
        let mut p = Panes::new(pane());
        p.split(true, pane());
        p.rects = vec![
            (1, Rect::from_min_max(Pos2::ZERO, Pos2::new(100.0, 100.0))),
            (
                2,
                Rect::from_min_max(Pos2::new(105.0, 0.0), Pos2::new(200.0, 100.0)),
            ),
        ];
        p.focus = 1;
        p.go(Dir::Right);
        assert_eq!(p.focus, 2);
        p.go(Dir::Right);
        assert_eq!(p.focus, 2);
        p.go(Dir::Left);
        assert_eq!(p.focus, 1);
        p.go(Dir::Up);
        assert_eq!(p.focus, 1);
    }
}
