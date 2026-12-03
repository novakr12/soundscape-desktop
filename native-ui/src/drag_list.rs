use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::{self, key};
use iced::mouse;
use iced::overlay;
use iced::{Background, Border, Color, Element, Event, Length, Point, Rectangle, Size, Vector};

const DRAG_THRESHOLD_PX: f32 = 6.0;
const GRIP_HOTZONE_PX: f32 = 36.0;

pub fn drop_slot_for_y(rows: &[(f32, f32)], y: f32) -> usize {
    for (i, &(top, bottom)) in rows.iter().enumerate() {
        let mid = (top + bottom) * 0.5;
        if y < mid {
            return i;
        }
    }
    rows.len()
}

pub fn target_index_for_slot(from: usize, slot: usize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    if slot == from || slot == from + 1 {
        return from.min(len - 1);
    }
    let raw = if slot > from { slot - 1 } else { slot };
    raw.min(len - 1)
}

#[derive(Debug, Default)]
struct DragState {
    candidate: Option<Candidate>,
}

#[derive(Debug, Clone, Copy)]
struct Candidate {
    from: usize,
    start_y: f32,
    current_y: f32,
    activated: bool,
    slot: usize,
    captured_press: bool,
}

pub fn drag_list<'a, Message: 'a>(
    items: Vec<Element<'a, Message>>,
    spacing: f32,
    accent: Color,
    on_move: fn(usize, usize) -> Message,
) -> Element<'a, Message> {
    Element::new(DragList {
        items,
        spacing,
        accent,
        on_move,
    })
}

pub struct DragList<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    items: Vec<Element<'a, Message, Theme, Renderer>>,
    spacing: f32,
    accent: Color,
    on_move: fn(usize, usize) -> Message,
}

impl<'a, Message, Theme, Renderer> DragList<'a, Message, Theme, Renderer> {
    fn row_bounds(layout: Layout<'_>) -> Vec<(f32, f32)> {
        layout
            .children()
            .map(|child| {
                let b = child.bounds();
                (b.y, b.y + b.height)
            })
            .collect()
    }
}

impl<'a, Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for DragList<'a, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn size_hint(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let child_limits =
            layout::Limits::new(Size::ZERO, Size::new(limits.max().width, f32::INFINITY));
        let mut nodes = Vec::with_capacity(self.items.len());
        let mut y = 0.0f32;
        let mut max_w = 0.0f32;
        for (item, child_tree) in self.items.iter_mut().zip(tree.children.iter_mut()) {
            let mut node = item
                .as_widget_mut()
                .layout(child_tree, renderer, &child_limits);
            let h = node.size().height;
            node.move_to_mut(Point::new(0.0, y));
            max_w = max_w.max(node.size().width);
            y += h + self.spacing;
            nodes.push(node);
        }
        let total_h = if nodes.is_empty() {
            0.0
        } else {
            (y - self.spacing).max(0.0)
        };
        let resolved = limits.resolve(Length::Fill, Length::Shrink, Size::new(max_w, total_h));
        layout::Node::with_children(resolved, nodes)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<DragState>();
        let active = state
            .candidate
            .filter(|c| c.activated && c.from < self.items.len());
        let child_cursor = if active.is_some() {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };

        if let Some(drag) = active
            && let Some(row_layout) = layout.children().nth(drag.from)
        {
            renderer.fill_quad(
                Quad {
                    bounds: row_layout.bounds(),
                    border: Border {
                        color: Color {
                            a: 0.45,
                            ..self.accent
                        },
                        width: 1.5,
                        radius: 6.0.into(),
                    },
                    ..Quad::default()
                },
                Background::Color(Color {
                    a: 0.10,
                    ..self.accent
                }),
            );
        }

        for ((item, child_tree), child_layout) in self
            .items
            .iter()
            .zip(tree.children.iter())
            .zip(layout.children())
        {
            item.as_widget().draw(
                child_tree,
                renderer,
                theme,
                style,
                child_layout,
                child_cursor,
                viewport,
            );
        }

        if let Some(drag) = active
            && drag.slot != drag.from
            && drag.slot != drag.from + 1
        {
            let row_rects: Vec<Rectangle> = layout.children().map(|l| l.bounds()).collect();
            if !row_rects.is_empty() {
                let bar_y = if drag.slot < row_rects.len() {
                    row_rects[drag.slot].y - self.spacing * 0.5 - 1.5
                } else {
                    let last = row_rects[row_rects.len() - 1];
                    last.y + last.height + 1.5
                };
                let bar_bounds = Rectangle {
                    x: layout.bounds().x,
                    y: bar_y.max(layout.bounds().y),
                    width: layout.bounds().width,
                    height: 3.0,
                };
                renderer.fill_quad(
                    Quad {
                        bounds: bar_bounds,
                        border: Border {
                            radius: 2.0.into(),
                            ..Border::default()
                        },
                        ..Quad::default()
                    },
                    Background::Color(self.accent),
                );
            }
        }
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<DragState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(DragState::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.items.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.items);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((item, child_tree), child_layout) in self
            .items
            .iter_mut()
            .zip(tree.children.iter_mut())
            .zip(layout.children())
        {
            item.as_widget_mut()
                .operate(child_tree, child_layout, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<DragState>();
        if state.candidate.is_some_and(|c| c.from >= self.items.len()) {
            state.candidate = None;
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if self.items.len() >= 2 =>
            {
                if let Some(pos) = cursor.position()
                    && layout.bounds().contains(pos)
                {
                    let rows = Self::row_bounds(layout);
                    for (i, child_layout) in layout.children().enumerate() {
                        let cb = child_layout.bounds();
                        if cb.contains(pos) {
                            let from_grip = pos.x - cb.x <= GRIP_HOTZONE_PX;
                            let slot = drop_slot_for_y(&rows, pos.y);
                            state.candidate = Some(Candidate {
                                from: i,
                                start_y: pos.y,
                                current_y: pos.y,
                                activated: from_grip,
                                slot,
                                captured_press: from_grip,
                            });
                            if from_grip {
                                shell.capture_event();
                                shell.request_redraw();
                                return;
                            }
                            break;
                        }
                    }
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if let Some(mut drag) = state.candidate {
                    drag.current_y = position.y;
                    if !drag.activated && (position.y - drag.start_y).abs() >= DRAG_THRESHOLD_PX {
                        drag.activated = true;
                    }
                    if drag.activated {
                        let rows = Self::row_bounds(layout);
                        drag.slot = drop_slot_for_y(&rows, position.y);
                        state.candidate = Some(drag);
                        shell.capture_event();
                        shell.request_redraw();
                        return;
                    }
                    state.candidate = Some(drag);
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(drag) = state.candidate.take()
                    && drag.activated
                {
                    if !drag.captured_press {
                        for ((item, child_tree), child_layout) in self
                            .items
                            .iter_mut()
                            .zip(tree.children.iter_mut())
                            .zip(layout.children())
                        {
                            item.as_widget_mut().update(
                                child_tree,
                                event,
                                child_layout,
                                mouse::Cursor::Unavailable,
                                renderer,
                                clipboard,
                                shell,
                                viewport,
                            );
                        }
                    }
                    let target = target_index_for_slot(drag.from, drag.slot, self.items.len());
                    if target != drag.from {
                        shell.publish((self.on_move)(drag.from, target));
                    }
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key::Named::Escape),
                ..
            }) if state.candidate.is_some_and(|c| c.activated) => {
                state.candidate = None;
                shell.capture_event();
                shell.request_redraw();
                return;
            }
            _ => {}
        }

        let effective_cursor = if state.candidate.is_some_and(|c| c.activated) {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };

        for ((item, child_tree), child_layout) in self
            .items
            .iter_mut()
            .zip(tree.children.iter_mut())
            .zip(layout.children())
        {
            item.as_widget_mut().update(
                child_tree,
                event,
                child_layout,
                effective_cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<DragState>();
        if state.candidate.is_some_and(|c| c.activated) {
            return mouse::Interaction::Grabbing;
        }
        if self.items.len() >= 2
            && let Some(pos) = cursor.position()
        {
            for child_layout in layout.children() {
                let cb = child_layout.bounds();
                if cb.contains(pos) && pos.x - cb.x <= GRIP_HOTZONE_PX {
                    return mouse::Interaction::Grab;
                }
            }
        }
        for ((item, child_tree), child_layout) in self
            .items
            .iter()
            .zip(tree.children.iter())
            .zip(layout.children())
        {
            let interaction = item.as_widget().mouse_interaction(
                child_tree,
                child_layout,
                cursor,
                viewport,
                renderer,
            );
            if interaction != mouse::Interaction::None {
                return interaction;
            }
        }
        mouse::Interaction::None
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.items
            .iter_mut()
            .zip(tree.children.iter_mut())
            .zip(layout.children())
            .find_map(|((item, child_tree), child_layout)| {
                item.as_widget_mut().overlay(
                    child_tree,
                    child_layout,
                    renderer,
                    viewport,
                    translation,
                )
            })
    }
}

impl<'a, Message, Theme, Renderer> From<DragList<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(widget: DragList<'a, Message, Theme, Renderer>) -> Self {
        Element::new(widget)
    }
}

#[cfg(test)]
mod tests {
    use super::{drop_slot_for_y, target_index_for_slot};

    #[test]
    fn maps_pointer_y_to_insertion_slot_and_target_index() {
        let rows = [(0.0, 50.0), (58.0, 108.0), (116.0, 166.0), (174.0, 224.0)];
        assert_eq!(drop_slot_for_y(&rows, 10.0), 0);
        assert_eq!(drop_slot_for_y(&rows, 30.0), 1);
        assert_eq!(drop_slot_for_y(&rows, 80.0), 1);
        assert_eq!(drop_slot_for_y(&rows, 90.0), 2);
        assert_eq!(drop_slot_for_y(&rows, 210.0), 4);

        assert_eq!(target_index_for_slot(1, 0, 4), 0);
        assert_eq!(target_index_for_slot(1, 1, 4), 1);
        assert_eq!(target_index_for_slot(1, 2, 4), 1);
        assert_eq!(target_index_for_slot(1, 3, 4), 2);
        assert_eq!(target_index_for_slot(1, 4, 4), 3);
        assert_eq!(target_index_for_slot(3, 0, 4), 0);
        assert_eq!(target_index_for_slot(0, 4, 4), 3);
    }
}
