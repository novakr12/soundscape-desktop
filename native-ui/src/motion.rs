use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, layout, overlay, renderer};
use iced::time::{Duration, Instant};
use iced::{Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Transformation};
use iced::{Vector, mouse, window};
use std::hash::{DefaultHasher, Hash, Hasher};

const ENTER: Duration = Duration::from_millis(160);
const POP: Duration = Duration::from_millis(220);
const POP_SCALE: f32 = 0.28;
const SCRIM_ALPHA: f32 = 0.48;

#[derive(Clone, Copy, PartialEq)]
enum Effect {
    Modal,
    Page,
    SlideLeft,
    Pop,
}

pub struct Motion<'a, Message> {
    content: Element<'a, Message>,
    effect: Effect,
    key: u64,
}

pub fn modal<'a, Message>(content: impl Into<Element<'a, Message>>) -> Motion<'a, Message> {
    Motion::new(content, Effect::Modal, 0)
}

pub fn page<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    key: &impl Hash,
) -> Motion<'a, Message> {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    Motion::new(content, Effect::Page, hasher.finish())
}

pub fn slide_left<'a, Message>(content: impl Into<Element<'a, Message>>) -> Motion<'a, Message> {
    Motion::new(content, Effect::SlideLeft, 0)
}

pub fn pop<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    taps: u64,
) -> Motion<'a, Message> {
    Motion::new(content, Effect::Pop, taps)
}

impl<'a, Message> Motion<'a, Message> {
    fn new(content: impl Into<Element<'a, Message>>, effect: Effect, key: u64) -> Self {
        Self {
            content: content.into(),
            effect,
            key,
        }
    }
}

struct State {
    key: u64,
    started: Option<Instant>,
    progress: f32,
}

impl State {
    fn new(effect: Effect, key: u64) -> Self {
        Self {
            key,
            started: None,
            progress: if effect == Effect::Pop { 1.0 } else { 0.0 },
        }
    }

    fn follow(&mut self, key: u64) {
        if self.key != key {
            *self = Self {
                key,
                started: None,
                progress: 0.0,
            };
        }
    }

    fn step(&mut self, now: Instant, duration: Duration) -> bool {
        if self.progress >= 1.0 {
            return false;
        }
        let started = *self.started.get_or_insert(now);
        let elapsed = now.saturating_duration_since(started);
        self.progress = (elapsed.as_secs_f32() / duration.as_secs_f32()).min(1.0);
        self.progress < 1.0
    }
}

fn scale_around(bounds: Rectangle, scale: f32) -> Transformation {
    let center = bounds.center();
    Transformation::translate(center.x, center.y)
        * Transformation::scale(scale)
        * Transformation::translate(-center.x, -center.y)
}

fn fill(renderer: &mut Renderer, bounds: Rectangle, color: Color) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            ..renderer::Quad::default()
        },
        color,
    );
}

impl<Message> Widget<Message, Theme, Renderer> for Motion<'_, Message> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::new(self.effect, self.key))
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.state.downcast_mut::<State>().follow(self.key);
        tree.diff_children(std::slice::from_ref(&self.content));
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
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let duration = if self.effect == Effect::Pop {
                POP
            } else {
                ENTER
            };
            if tree.state.downcast_mut::<State>().step(*now, duration) {
                shell.request_redraw();
            }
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
        let progress = tree.state.downcast_ref::<State>().progress;
        let left = (1.0 - progress).powi(3);
        let bounds = layout.bounds();
        if self.effect == Effect::Modal {
            fill(
                renderer,
                bounds,
                Color::BLACK.scale_alpha(SCRIM_ALPHA * (1.0 - left)),
            );
        }
        let content = |renderer: &mut Renderer| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
        };
        if progress >= 1.0 {
            return content(renderer);
        }
        match self.effect {
            Effect::Modal => renderer.with_translation(Vector::new(0.0, 10.0 * left), content),
            Effect::SlideLeft => renderer.with_translation(Vector::new(20.0 * left, 0.0), content),
            Effect::Page => {
                renderer.with_layer(bounds, |renderer| {
                    renderer.with_translation(Vector::new(0.0, 8.0 * left), content);
                });
                renderer.with_layer(bounds, |renderer| {
                    fill(
                        renderer,
                        bounds,
                        theme.palette().background.scale_alpha(left),
                    );
                });
            }
            Effect::Pop => {
                let scale = 1.0 + POP_SCALE * (progress * std::f32::consts::PI).sin();
                renderer.with_transformation(scale_around(bounds, scale), content);
            }
        }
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

impl<'a, Message: 'a> From<Motion<'a, Message>> for Element<'a, Message> {
    fn from(motion: Motion<'a, Message>) -> Self {
        Element::new(motion)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_plays_once_and_again_only_for_a_new_key() {
        let start = Instant::now();
        let mut page = State::new(Effect::Page, 1);
        assert!(page.step(start, ENTER));
        assert!(page.step(start + ENTER / 2, ENTER));
        assert!(!page.step(start + ENTER, ENTER));
        page.follow(1);
        assert!(!page.step(start + ENTER * 2, ENTER));
        page.follow(2);
        assert!(page.step(start + ENTER * 2, ENTER));

        let mut heart = State::new(Effect::Pop, 0);
        assert!(!heart.step(start, POP));
        heart.follow(1);
        assert!(heart.step(start, POP));
    }

    #[test]
    fn pop_scales_around_the_middle() {
        let bounds = Rectangle::new(iced::Point::new(10.0, 20.0), Size::new(20.0, 20.0));
        let popped = bounds * scale_around(bounds, 1.5);
        assert_eq!(popped.center(), bounds.center());
        assert_eq!(popped.width, 30.0);
    }
}
