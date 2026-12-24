use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard;
use iced::mouse;
use iced::overlay;
use iced::window;
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};
use std::time::{Duration, Instant};

pub const PIXELS_PER_LINE: f32 = 96.0;
const SHORTEST_MS: f32 = 100.0;
const LONGEST_MS: f32 = 200.0;
const RAMP_START_PX: f32 = 120.0;
const RAMP_END_PX: f32 = 480.0;
const MOST_CATCH_UP: Duration = Duration::from_millis(17);
const HOVER_PAUSE: Duration = Duration::from_millis(150);
const WHEEL_NOTIFY_INTERVAL: Duration = Duration::from_secs(1);

pub fn duration_ms(distance: f32) -> f32 {
    let share = ((distance.abs() - RAMP_START_PX) / (RAMP_END_PX - RAMP_START_PX)).clamp(0.0, 1.0);
    LONGEST_MS - share * (LONGEST_MS - SHORTEST_MS)
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Glide {
    start: Option<Instant>,
    last: Option<Instant>,
    duration_ms: f32,
    total: f32,
    lead: f32,
    done: f32,
}

impl Glide {
    fn progress(&self, now: Instant) -> f32 {
        let Some(start) = self.start else {
            return 1.0;
        };
        let ms = now.saturating_duration_since(start).as_secs_f32() * 1000.0;
        (ms / self.duration_ms).clamp(0.0, 1.0)
    }

    fn travelled(&self, u: f32) -> f32 {
        let ease = u * u * (3.0 - 2.0 * u);
        let launch = u * (1.0 - u) * (1.0 - u);
        self.total * ease + self.lead * launch
    }

    fn speed(&self, u: f32) -> f32 {
        let ease = 6.0 * u * (1.0 - u);
        let launch = (1.0 - u) * (1.0 - 3.0 * u);
        (self.total * ease + self.lead * launch) / self.duration_ms
    }

    fn add(&mut self, delta: f32, now: Instant) {
        let (from, left, speed) = match self.last {
            Some(last) => (
                last.max(now - MOST_CATCH_UP),
                self.total - self.done,
                self.speed(self.progress(last)),
            ),
            None => (now, 0.0, 0.0),
        };
        let (left, speed) = if left * delta < 0.0 {
            (0.0, 0.0)
        } else {
            (left, speed)
        };
        let total = left + delta;
        let duration_ms = duration_ms(total);
        let lead = if speed * total > 0.0 {
            let most = 3.0 * total.abs();
            (speed * duration_ms).clamp(-most, most)
        } else {
            0.0
        };
        *self = Glide {
            start: Some(from),
            last: Some(from),
            duration_ms,
            total,
            lead,
            done: 0.0,
        };
    }

    fn tick(&mut self, now: Instant) -> f32 {
        if self.start.is_none() {
            return 0.0;
        }
        self.last = self.last.max(Some(now));
        let u = self.progress(now);
        let at = if u >= 1.0 {
            self.total
        } else {
            self.travelled(u)
        };
        let moved = at - self.done;
        self.done = at;
        if u >= 1.0 {
            *self = Glide::default();
        }
        moved
    }

    fn active(&self) -> bool {
        self.start.is_some()
    }
}

#[derive(Debug, Default)]
pub struct GlideState {
    x: Glide,
    y: Glide,
    aim: Option<Point>,
    shift_held: bool,
    hover_back_at: Option<Instant>,
    last_wheel_notify: Option<Instant>,
}

impl GlideState {
    pub fn add(&mut self, dx: f32, dy: f32, now: Instant) {
        if dx != 0.0 {
            self.x.add(dx, now);
        }
        if dy != 0.0 {
            self.y.add(dy, now);
        }
    }

    pub fn active(&self) -> bool {
        self.x.active() || self.y.active()
    }

    pub fn stop(&mut self) {
        self.x = Glide::default();
        self.y = Glide::default();
    }

    pub fn pause_hover(&mut self, now: Instant) -> Instant {
        let back = now + HOVER_PAUSE;
        self.hover_back_at = Some(back);
        back
    }

    pub fn resume_hover(&mut self) {
        self.hover_back_at = None;
    }

    pub fn hover_paused(&self, now: Instant) -> bool {
        self.active() || self.hover_back_at.is_some_and(|back| now < back)
    }

    pub fn should_notify_wheel(&mut self, now: Instant) -> bool {
        if self
            .last_wheel_notify
            .is_some_and(|prev| now.saturating_duration_since(prev) < WHEEL_NOTIFY_INTERVAL)
        {
            return false;
        }
        self.last_wheel_notify = Some(now);
        true
    }

    pub fn tick(&mut self, now: Instant) -> Option<(f32, f32)> {
        if !self.active() {
            return None;
        }
        let moved = (self.x.tick(now), self.y.tick(now));
        (moved.0 != 0.0 || moved.1 != 0.0).then_some(moved)
    }
}

pub fn smooth_scroll<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(SmoothScroll {
        content: content.into(),
        horizontal: false,
        on_wheel: None,
    })
}

pub fn smooth_scroll_with_wheel<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    on_wheel: fn() -> Message,
) -> Element<'a, Message> {
    Element::new(SmoothScroll {
        content: content.into(),
        horizontal: false,
        on_wheel: Some(on_wheel),
    })
}

pub struct SmoothScroll<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    horizontal: bool,
    on_wheel: Option<fn() -> Message>,
}

impl<'a, Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for SmoothScroll<'a, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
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
        let state = tree.state.downcast_ref::<GlideState>();
        let cursor = if state.hover_paused(Instant::now()) {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<GlideState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(GlideState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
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
        let state = tree.state.downcast_mut::<GlideState>();
        let bounds = layout.bounds();

        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(mods)) => {
                state.shift_held = mods.shift();
            }
            Event::Mouse(mouse::Event::ButtonPressed(_)) if cursor.is_over(bounds) => {
                state.stop();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.hover_back_at.is_some() => {
                state.resume_hover();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                let now = Instant::now();
                if let Some(notify) = self.on_wheel
                    && state.should_notify_wheel(now)
                {
                    shell.publish(notify());
                }
                let back = state.pause_hover(now);
                shell.request_redraw_at(back);
                match *delta {
                    mouse::ScrollDelta::Lines { x, y } => {
                        let (raw_x, raw_y) = if state.shift_held { (y, x) } else { (x, y) };
                        let dx = if self.horizontal {
                            raw_x * PIXELS_PER_LINE
                        } else {
                            0.0
                        };
                        let dy = raw_y * PIXELS_PER_LINE;
                        if dx != 0.0 || dy != 0.0 {
                            state.add(dx, dy, now);
                            state.aim = cursor.position();
                            shell.capture_event();
                            shell.request_redraw();
                            return;
                        }
                    }
                    mouse::ScrollDelta::Pixels { .. } => {
                        state.stop();
                    }
                }
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                let hover = if state.hover_paused(*now) {
                    mouse::Cursor::Unavailable
                } else {
                    cursor
                };
                self.content.as_widget_mut().update(
                    &mut tree.children[0],
                    event,
                    layout,
                    hover,
                    renderer,
                    clipboard,
                    shell,
                    viewport,
                );
                if let Some((step_x, step_y)) = state.tick(*now) {
                    let wheel = Event::Mouse(mouse::Event::WheelScrolled {
                        delta: mouse::ScrollDelta::Pixels {
                            x: step_x,
                            y: step_y,
                        },
                    });
                    let aim = state
                        .aim
                        .filter(|point| bounds.contains(*point))
                        .unwrap_or_else(|| bounds.center());
                    let mut published = Vec::new();
                    let mut glide_shell = Shell::new(&mut published);
                    self.content.as_widget_mut().update(
                        &mut tree.children[0],
                        &wheel,
                        layout,
                        mouse::Cursor::Available(aim),
                        renderer,
                        clipboard,
                        &mut glide_shell,
                        viewport,
                    );
                    shell.request_redraw_at(glide_shell.redraw_request());
                    if glide_shell.is_layout_invalid() {
                        shell.invalidate_layout();
                    }
                    if glide_shell.are_widgets_invalid() {
                        shell.invalidate_widgets();
                    }
                    for message in published {
                        shell.publish(message);
                    }
                }
                if state.active() {
                    shell.request_redraw();
                }
                return;
            }
            _ => {}
        }

        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message, Theme, Renderer> From<SmoothScroll<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(widget: SmoothScroll<'a, Message, Theme, Renderer>) -> Self {
        Element::new(widget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(glide: &mut GlideState, from: Instant, frames: u32, frame: Duration) -> Vec<f32> {
        (1..=frames)
            .map_while(|i| glide.tick(from + frame * i).map(|(_, dy)| dy))
            .collect()
    }

    #[test]
    fn eases_in_and_out_and_lands_exactly() {
        let mut glide = GlideState::default();
        let start = Instant::now();
        glide.add(0.0, -PIXELS_PER_LINE, start);
        let steps = run(&mut glide, start, 60, Duration::from_millis(8));
        assert!(!glide.active());
        assert!((steps.iter().sum::<f32>() + PIXELS_PER_LINE).abs() < 0.01);
        let middle = steps[steps.len() / 2].abs();
        assert!(steps[0].abs() < middle && steps.last().unwrap().abs() < middle);
        assert!(steps.iter().all(|step| *step <= 0.0));
    }

    #[test]
    fn takes_longer_for_small_jumps_like_chromium() {
        assert_eq!(duration_ms(PIXELS_PER_LINE), 200.0);
        assert_eq!(duration_ms(-600.0), 100.0);
        assert!(duration_ms(300.0) > 100.0 && duration_ms(300.0) < 200.0);
    }

    #[test]
    fn more_notches_keep_moving_without_stalling_or_overshooting() {
        let mut glide = GlideState::default();
        let start = Instant::now();
        let frame = Duration::from_millis(8);
        glide.add(0.0, 96.0, start);
        let mut steps = run(&mut glide, start, 6, frame);
        let resumed = start + frame * 6;
        glide.add(0.0, 96.0, resumed);
        steps.extend(run(&mut glide, resumed, 60, frame));
        assert!((steps.iter().sum::<f32>() - 192.0).abs() < 0.01);
        assert!(steps.iter().all(|step| *step >= 0.0));
        assert!(steps[6] >= steps[5] * 0.8);
    }

    #[test]
    fn notches_between_frames_lose_no_distance() {
        let mut glide = GlideState::default();
        let start = Instant::now();
        let frame = Duration::from_millis(16);
        glide.add(0.0, 96.0, start);
        let mut steps = run(&mut glide, start, 4, frame);
        let resumed = start + frame * 4;
        glide.add(0.0, 96.0, resumed + Duration::from_millis(13));
        steps.extend(run(&mut glide, resumed, 60, frame));
        assert!((steps.iter().sum::<f32>() - 192.0).abs() < 0.01);
        assert!(steps[4] >= steps[3] * 0.8);
    }

    #[test]
    fn a_notch_back_ignores_what_was_left() {
        let mut glide = GlideState::default();
        let start = Instant::now();
        let frame = Duration::from_millis(16);
        glide.add(0.0, 480.0, start);
        run(&mut glide, start, 2, frame);
        let turned = start + frame * 2;
        glide.add(0.0, -96.0, turned);
        let steps = run(&mut glide, turned, 60, frame);
        assert!((steps.iter().sum::<f32>() + 96.0).abs() < 0.01);
        assert!(steps.iter().all(|step| *step <= 0.0));
    }

    #[test]
    fn same_distance_whatever_the_frame_rate() {
        for frame_ms in [4, 8, 16, 33, 70] {
            let mut glide = GlideState::default();
            let start = Instant::now();
            glide.add(0.0, 250.0, start);
            let steps = run(&mut glide, start, 200, Duration::from_millis(frame_ms));
            assert!(
                (steps.iter().sum::<f32>() - 250.0).abs() < 0.01,
                "{frame_ms} ms frames"
            );
        }
    }

    #[test]
    fn pauses_hover_while_scrolling_and_briefly_after() {
        let mut glide = GlideState::default();
        let start = Instant::now();
        assert!(!glide.hover_paused(start));
        let back = glide.pause_hover(start);
        glide.add(0.0, 96.0, start);
        assert!(glide.hover_paused(start + Duration::from_millis(500)));
        glide.stop();
        assert!(glide.hover_paused(back - Duration::from_millis(1)));
        assert!(!glide.hover_paused(back));
        glide.pause_hover(start);
        glide.resume_hover();
        assert!(!glide.hover_paused(start));
    }

    #[test]
    fn reversing_starts_fresh_and_stop_halts() {
        let mut glide = GlideState::default();
        let start = Instant::now();
        glide.add(0.0, -120.0, start);
        glide.tick(start + Duration::from_millis(40));
        glide.add(0.0, 300.0, start + Duration::from_millis(40));
        assert_eq!(glide.y.lead, 0.0);
        glide.stop();
        assert!(!glide.active());
        assert_eq!(glide.tick(start + Duration::from_millis(60)), None);
    }

    #[test]
    fn throttles_wheel_notifications_to_once_per_second() {
        let mut glide = GlideState::default();
        let start = Instant::now();
        assert!(glide.should_notify_wheel(start));
        assert!(!glide.should_notify_wheel(start + Duration::from_millis(250)));
        assert!(!glide.should_notify_wheel(start + Duration::from_millis(999)));
        assert!(glide.should_notify_wheel(start + Duration::from_secs(1)));
    }
}
