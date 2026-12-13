use crate::theme::surface_color;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::{self, key};
use iced::mouse;
use iced::overlay;
use iced::{
    Background, Border, Color, Element, Event, Length, Point, Rectangle, Shadow, Size, Vector,
};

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

pub fn row_shift_y(index: usize, from: usize, target: usize, dragged_step: f32) -> f32 {
    if index == from || target == from {
        return 0.0;
    }
    if target > from && index > from && index <= target {
        -dragged_step
    } else if target < from && index >= target && index < from {
        dragged_step
    } else {
        0.0
    }
}

pub fn placeholder_bounds(rows: &[Rectangle], from: usize, target: usize) -> Option<Rectangle> {
    let from_rect = *rows.get(from)?;
    let target_rect = *rows.get(target)?;
    let y = if target == from {
        from_rect.y
    } else if target < from {
        target_rect.y
    } else {
        target_rect.y + target_rect.height - from_rect.height
    };
    Some(Rectangle { y, ..from_rect })
}

pub fn drag_offset_y(
    from_rect: Rectangle,
    list_bounds: Rectangle,
    start_y: f32,
    current_y: f32,
) -> f32 {
    let raw_top = from_rect.y + (current_y - start_y);
    let max_top = (list_bounds.y + list_bounds.height - from_rect.height).max(list_bounds.y);
    let clamped_top = raw_top.clamp(list_bounds.y, max_top);
    clamped_top - from_rect.y
}

fn pointer_pos(cursor: mouse::Cursor, fallback: Point) -> Point {
    match cursor {
        mouse::Cursor::Available(pos) | mouse::Cursor::Levitating(pos) => pos,
        mouse::Cursor::Unavailable => fallback,
    }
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
    drag_list_from(items, spacing, accent, 0, on_move)
}

pub fn drag_list_from<'a, Message: 'a>(
    items: Vec<Element<'a, Message>>,
    spacing: f32,
    accent: Color,
    base_index: usize,
    on_move: fn(usize, usize) -> Message,
) -> Element<'a, Message> {
    Element::new(DragList {
        items,
        spacing,
        accent,
        base_index,
        on_move,
    })
}

pub struct DragList<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    items: Vec<Element<'a, Message, Theme, Renderer>>,
    spacing: f32,
    accent: Color,
    base_index: usize,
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

impl<'a, Message, Renderer> Widget<Message, iced::Theme, Renderer>
    for DragList<'a, Message, iced::Theme, Renderer>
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
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<DragState>();
        let active = state
            .candidate
            .filter(|c| c.activated && c.from < self.items.len());
        let Some(drag) = active else {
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
                    cursor,
                    viewport,
                );
            }
            return;
        };

        let child_cursor = mouse::Cursor::Unavailable;
        let row_rects: Vec<Rectangle> = layout.children().map(|l| l.bounds()).collect();
        let target = target_index_for_slot(drag.from, drag.slot, self.items.len());
        let from_rect = row_rects[drag.from];
        let dragged_step = from_rect.height + self.spacing;

        if let Some(slot_bounds) = placeholder_bounds(&row_rects, drag.from, target) {
            let (fill_alpha, border_alpha) = if target != drag.from {
                (0.08, 0.55)
            } else {
                (0.04, 0.25)
            };
            renderer.fill_quad(
                Quad {
                    bounds: slot_bounds,
                    border: Border {
                        color: Color {
                            a: border_alpha,
                            ..self.accent
                        },
                        width: 1.5,
                        radius: 6.0.into(),
                    },
                    ..Quad::default()
                },
                Background::Color(Color {
                    a: fill_alpha,
                    ..self.accent
                }),
            );
        }

        for (i, ((item, child_tree), child_layout)) in self
            .items
            .iter()
            .zip(tree.children.iter())
            .zip(layout.children())
            .enumerate()
        {
            if i == drag.from {
                continue;
            }
            let shift = row_shift_y(i, drag.from, target, dragged_step);
            if shift != 0.0 {
                let shifted_viewport = Rectangle {
                    y: viewport.y - shift,
                    ..*viewport
                };
                renderer.with_translation(Vector::new(0.0, shift), |renderer| {
                    item.as_widget().draw(
                        child_tree,
                        renderer,
                        theme,
                        style,
                        child_layout,
                        child_cursor,
                        &shifted_viewport,
                    );
                });
            } else {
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
        }

        if let Some(dragged_layout) = layout.children().nth(drag.from) {
            let drag_dy = drag_offset_y(from_rect, layout.bounds(), drag.start_y, drag.current_y);
            let shifted_viewport = Rectangle {
                y: viewport.y - drag_dy,
                ..*viewport
            };
            let dragged_item = &self.items[drag.from];
            let dragged_tree = &tree.children[drag.from];
            let surface = surface_color(theme);
            let accent = self.accent;

            renderer.with_layer(*viewport, |renderer| {
                renderer.with_translation(Vector::new(0.0, drag_dy), |renderer| {
                    renderer.fill_quad(
                        Quad {
                            bounds: from_rect,
                            border: Border {
                                radius: 6.0.into(),
                                ..Border::default()
                            },
                            shadow: Shadow {
                                color: Color {
                                    a: 0.35,
                                    ..Color::BLACK
                                },
                                offset: Vector::new(0.0, 6.0),
                                blur_radius: 14.0,
                            },
                            ..Quad::default()
                        },
                        Background::Color(surface),
                    );
                    dragged_item.as_widget().draw(
                        dragged_tree,
                        renderer,
                        theme,
                        style,
                        dragged_layout,
                        child_cursor,
                        &shifted_viewport,
                    );
                    renderer.fill_quad(
                        Quad {
                            bounds: from_rect,
                            border: Border {
                                color: Color { a: 0.85, ..accent },
                                width: 1.5,
                                radius: 6.0.into(),
                            },
                            ..Quad::default()
                        },
                        Background::Color(Color::TRANSPARENT),
                    );
                });
            });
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
                    let pos = pointer_pos(cursor, *position);
                    drag.current_y = pos.y;
                    if !drag.activated && (pos.y - drag.start_y).abs() >= DRAG_THRESHOLD_PX {
                        drag.activated = true;
                    }
                    if drag.activated {
                        let rows = Self::row_bounds(layout);
                        drag.slot = drop_slot_for_y(&rows, pos.y);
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
                        shell.publish((self.on_move)(
                            self.base_index + drag.from,
                            self.base_index + target,
                        ));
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
    ) -> Option<overlay::Element<'b, Message, iced::Theme, Renderer>> {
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

impl<'a, Message, Renderer> From<DragList<'a, Message, iced::Theme, Renderer>>
    for Element<'a, Message, iced::Theme, Renderer>
where
    Message: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(widget: DragList<'a, Message, iced::Theme, Renderer>) -> Self {
        Element::new(widget)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Rectangle, drag_offset_y, drop_slot_for_y, placeholder_bounds, row_shift_y,
        target_index_for_slot,
    };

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

    #[test]
    fn shifts_rows_around_dragged_item() {
        let step = 58.0;
        // Drag index 1 down to index 3: indices 2 and 3 move up by one step.
        assert_eq!(row_shift_y(0, 1, 3, step), 0.0);
        assert_eq!(row_shift_y(1, 1, 3, step), 0.0);
        assert_eq!(row_shift_y(2, 1, 3, step), -step);
        assert_eq!(row_shift_y(3, 1, 3, step), -step);

        // Drag index 3 up to index 1: indices 1 and 2 move down by one step.
        assert_eq!(row_shift_y(0, 3, 1, step), 0.0);
        assert_eq!(row_shift_y(1, 3, 1, step), step);
        assert_eq!(row_shift_y(2, 3, 1, step), step);
        assert_eq!(row_shift_y(3, 3, 1, step), 0.0);

        // Staying in place shifts nothing.
        for i in 0..4 {
            assert_eq!(row_shift_y(i, 2, 2, step), 0.0);
        }
    }

    #[test]
    fn places_drop_placeholder_for_equal_and_variable_heights() {
        let rows = [
            Rectangle::new([0.0, 0.0].into(), [300.0, 40.0].into()),
            Rectangle::new([0.0, 48.0].into(), [300.0, 50.0].into()),
            Rectangle::new([0.0, 106.0].into(), [300.0, 60.0].into()),
        ];

        // Staying at original index keeps original bounds.
        assert_eq!(placeholder_bounds(&rows, 1, 1), Some(rows[1]));

        // Moving up aligns top edge to target row's top edge.
        assert_eq!(
            placeholder_bounds(&rows, 1, 0),
            Some(Rectangle::new([0.0, 0.0].into(), [300.0, 50.0].into()))
        );

        // Moving down aligns bottom edge to target row's bottom edge.
        assert_eq!(
            placeholder_bounds(&rows, 0, 2),
            Some(Rectangle::new([0.0, 126.0].into(), [300.0, 40.0].into()))
        );
    }

    #[test]
    fn clamps_drag_offset_within_list_bounds() {
        let list = Rectangle::new([0.0, 100.0].into(), [300.0, 224.0].into());
        let row1 = Rectangle::new([0.0, 158.0].into(), [300.0, 50.0].into());

        assert_eq!(drag_offset_y(row1, list, 180.0, 210.0), 30.0);
        assert_eq!(drag_offset_y(row1, list, 180.0, 20.0), -58.0);
        assert_eq!(drag_offset_y(row1, list, 180.0, 500.0), 116.0);
    }
}
