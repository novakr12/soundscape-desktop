use crate::theme::surface_color;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::{self, key};
use iced::mouse;
use iced::overlay;
use iced::time::Instant;
use iced::window;
use iced::{
    Background, Border, Color, Element, Event, Length, Point, Rectangle, Shadow, Size, Vector,
};

const DRAG_THRESHOLD_PX: f32 = 6.0;
const GRIP_HOTZONE_PX: f32 = 36.0;
const SLIDE_SECS: f32 = 0.045;
const SETTLED_PX: f32 = 0.5;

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
    landing: Option<usize>,
    base_index: usize,
    offsets: Vec<f32>,
    last_frame: Option<Instant>,
}

impl DragState {
    fn dragged(&self) -> Option<Candidate> {
        self.candidate.filter(|c| c.activated)
    }

    fn follow_window(&mut self, base_index: usize, len: usize) {
        let shifted = |i: usize| (i + self.base_index).checked_sub(base_index);
        let mut offsets = vec![0.0; len];
        for (i, &offset) in self.offsets.iter().enumerate() {
            if let Some(slot) = shifted(i).and_then(|i| offsets.get_mut(i)) {
                *slot = offset;
            }
        }
        self.candidate = self.candidate.and_then(|c| {
            let from = shifted(c.from).filter(|&i| i < len)?;
            let slot = shifted(c.slot).unwrap_or(0).min(len);
            Some(Candidate { from, slot, ..c })
        });
        self.landing = self.landing.and_then(shifted).filter(|&i| i < len);
        self.offsets = offsets;
        self.base_index = base_index;
    }

    fn slide(&mut self, now: Instant, step: f32) -> bool {
        let elapsed = self
            .last_frame
            .map_or(0.0, |last| now.duration_since(last).as_secs_f32());
        let keep = (-elapsed / SLIDE_SECS).exp();
        let drag = self.dragged();
        let len = self.offsets.len();
        let mut moving = false;
        for (i, offset) in self.offsets.iter_mut().enumerate() {
            let goal = match drag {
                Some(drag) if drag.from == i => continue,
                Some(drag) => {
                    let target = target_index_for_slot(drag.from, drag.slot, len);
                    row_shift_y(i, drag.from, target, step)
                }
                None => 0.0,
            };
            let left = (*offset - goal) * keep;
            if left.abs() < SETTLED_PX {
                *offset = goal;
            } else {
                *offset = goal + left;
                moving = true;
            }
        }
        self.last_frame = moving.then_some(now);
        if !moving {
            self.landing = None;
        }
        moving
    }

    fn land(&mut self, rows: &[Rectangle], from: usize, target: usize, step: f32) {
        self.landing = Some(target);
        if target == from {
            return;
        }
        for (i, offset) in self.offsets.iter_mut().enumerate() {
            *offset -= row_shift_y(i, from, target, step);
        }
        let landed_y = placeholder_bounds(rows, from, target).map_or(rows[from].y, |b| b.y);
        let offset = self.offsets.remove(from) + rows[from].y - landed_y;
        self.offsets.insert(target, offset);
    }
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
    fn row_rects(layout: Layout<'_>) -> Vec<Rectangle> {
        layout.children().map(|child| child.bounds()).collect()
    }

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
        let drag = state.dragged();
        let lifted = drag.map(|d| d.from).or(state.landing);
        let child_cursor = if drag.is_some() {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };

        for (i, ((item, child_tree), child_layout)) in self
            .items
            .iter()
            .zip(tree.children.iter())
            .zip(layout.children())
            .enumerate()
        {
            if lifted == Some(i) {
                continue;
            }
            let shift = state.offsets.get(i).copied().unwrap_or(0.0);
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

        if let Some(lifted) = lifted
            && let Some(dragged_layout) = layout.children().nth(lifted)
        {
            let from_rect = dragged_layout.bounds();
            let drag_dy = state.offsets.get(lifted).copied().unwrap_or(0.0);
            let shifted_viewport = Rectangle {
                y: viewport.y - drag_dy,
                ..*viewport
            };
            let dragged_item = &self.items[lifted];
            let dragged_tree = &tree.children[lifted];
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
        tree::State::new(DragState {
            base_index: self.base_index,
            offsets: vec![0.0; self.items.len()],
            ..DragState::default()
        })
    }

    fn children(&self) -> Vec<Tree> {
        self.items.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.state
            .downcast_mut::<DragState>()
            .follow_window(self.base_index, self.items.len());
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

        match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                let step = state
                    .dragged()
                    .and_then(|drag| layout.children().nth(drag.from))
                    .map_or(0.0, |row| row.bounds().height + self.spacing);
                if state.slide(*now, step) {
                    shell.request_redraw();
                }
            }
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
                            state.landing = None;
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
                        if let Some(row) = layout.children().nth(drag.from) {
                            state.offsets[drag.from] = drag_offset_y(
                                row.bounds(),
                                layout.bounds(),
                                drag.start_y,
                                drag.current_y,
                            );
                        }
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
                    let rows = Self::row_rects(layout);
                    let step = rows[drag.from].height + self.spacing;
                    state.land(&rows, drag.from, target, step);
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
            }) if state.dragged().is_some() => {
                state.landing = state.candidate.take().map(|c| c.from);
                shell.capture_event();
                shell.request_redraw();
                return;
            }
            _ => {}
        }

        let effective_cursor = if state.dragged().is_some() {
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
        if state.dragged().is_some() {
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
        Candidate, DragState, Instant, Rectangle, drag_offset_y, drop_slot_for_y,
        placeholder_bounds, row_shift_y, target_index_for_slot,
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

    fn dragging(from: usize, slot: usize, base_index: usize, len: usize) -> DragState {
        DragState {
            candidate: Some(Candidate {
                from,
                start_y: 0.0,
                current_y: 0.0,
                activated: true,
                slot,
                captured_press: true,
            }),
            base_index,
            offsets: vec![0.0; len],
            ..DragState::default()
        }
    }

    #[test]
    fn rows_slide_apart_and_the_dropped_row_glides_home() {
        let step = 58.0;
        let rows: Vec<Rectangle> = (0..4)
            .map(|i| Rectangle::new([0.0, i as f32 * step].into(), [300.0, 50.0].into()))
            .collect();
        let start = Instant::now();
        let frame = std::time::Duration::from_millis(16);
        let mut state = dragging(0, 3, 0, 4);
        state.offsets[0] = 100.0;

        assert!(state.slide(start, step));
        assert!(state.slide(start + frame, step));
        assert!(state.offsets[1] < 0.0 && state.offsets[1] > -step);
        assert!(!state.slide(start + frame * 60, step));
        assert_eq!(state.offsets, [100.0, -step, -step, 0.0]);

        state.candidate = None;
        state.land(&rows, 0, 2, step);
        assert_eq!(state.offsets, [0.0, 0.0, 100.0 - 2.0 * step, 0.0]);
        assert_eq!(state.landing, Some(2));
        assert!(state.slide(start + frame * 61, step));
        assert!(!state.slide(start + frame * 120, step));
        assert_eq!(state.offsets, [0.0; 4]);
        assert_eq!(state.landing, None);
    }

    #[test]
    fn scrolling_a_long_queue_keeps_hold_of_the_same_song() {
        let mut state = dragging(5, 7, 10, 20);
        state.offsets[5] = 30.0;
        state.follow_window(13, 20);
        let held = state.candidate.unwrap();
        assert_eq!((held.from, held.slot), (2, 4));
        assert_eq!(state.offsets[2], 30.0);
        state.follow_window(16, 20);
        assert!(state.candidate.is_none());
    }
}
