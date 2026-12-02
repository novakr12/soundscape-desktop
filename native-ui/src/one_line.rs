use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::{self, Paragraph};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::alignment;
use iced::mouse;
use iced::widget::text::{LineHeight, Shaping, Wrapping};
use iced::{Color, Element, Font, Length, Pixels, Point, Rectangle, Size};

const ELLIPSIS: char = '…';

pub struct OneLine {
    content: String,
    size: Pixels,
    font: Option<Font>,
    color: Option<Color>,
    width: Length,
}

pub fn one_line(content: impl Into<String>) -> OneLine {
    OneLine {
        content: content.into(),
        size: Pixels(14.0),
        font: None,
        color: None,
        width: Length::Shrink,
    }
}

impl OneLine {
    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.size = size.into();
        self
    }

    pub fn font(mut self, font: Font) -> Self {
        self.font = Some(font);
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }
}

#[derive(Debug, PartialEq)]
struct LayoutKey {
    content: String,
    font: Font,
    size: Pixels,
    width: Length,
    available_bits: u32,
}

impl LayoutKey {
    fn matches(
        &self,
        content: &str,
        font: Font,
        size: Pixels,
        width: Length,
        available_bits: u32,
    ) -> bool {
        self.content == content
            && self.font == font
            && self.size == size
            && self.width == width
            && self.available_bits == available_bits
    }
}

struct State<P> {
    paragraph: P,
    key: Option<LayoutKey>,
    natural: Size,
}

pub fn fit(content: &str, max_width: f32, measure: impl Fn(&str) -> f32) -> String {
    if measure(content) <= max_width {
        return content.to_string();
    }
    let ends: Vec<usize> = content.char_indices().map(|(at, _)| at).collect();
    let candidate = |count: usize| format!("{}{ELLIPSIS}", content[..ends[count]].trim_end());
    let (mut low, mut high) = (0, ends.len());
    while low < high {
        let middle = (low + high).div_ceil(2);
        if middle < ends.len() && measure(&candidate(middle)) <= max_width {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    if low == 0 {
        ELLIPSIS.to_string()
    } else {
        candidate(low)
    }
}

impl OneLine {
    fn text<'a>(&self, content: &'a str, font: Font) -> text::Text<&'a str, Font> {
        text::Text {
            content,
            bounds: Size::INFINITE,
            size: self.size,
            line_height: LineHeight::default(),
            font,
            align_x: text::Alignment::Default,
            align_y: alignment::Vertical::Top,
            shaping: Shaping::Advanced,
            wrapping: Wrapping::None,
        }
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for OneLine
where
    Renderer: text::Renderer<Font = Font>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State<Renderer::Paragraph>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            paragraph: Renderer::Paragraph::default(),
            key: None,
            natural: Size::ZERO,
        })
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let font = self.font.unwrap_or_else(|| renderer.default_font());
        let available = limits.width(self.width).max().width;
        let available_bits = available.to_bits();
        let state = tree.state.downcast_mut::<State<Renderer::Paragraph>>();
        if state
            .key
            .as_ref()
            .is_none_or(|k| !k.matches(&self.content, font, self.size, self.width, available_bits))
        {
            let measure =
                |shown: &str| Renderer::Paragraph::with_text(self.text(shown, font)).min_width();
            let shown = fit(&self.content, available, measure);
            let paragraph = Renderer::Paragraph::with_text(self.text(&shown, font));
            state.natural = paragraph.min_bounds();
            state.paragraph = paragraph;
            state.key = Some(LayoutKey {
                content: self.content.clone(),
                font,
                size: self.size,
                width: self.width,
                available_bits,
            });
        }
        layout::Node::new(limits.width(self.width).resolve(
            self.width,
            Length::Shrink,
            state.natural,
        ))
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State<Renderer::Paragraph>>();
        let bounds = layout.bounds();
        renderer.fill_paragraph(
            &state.paragraph,
            Point::new(bounds.x, bounds.y),
            self.color.unwrap_or(style.text_color),
            bounds.intersection(viewport).unwrap_or(bounds),
        );
    }
}

impl<'a, Message, Theme, Renderer> From<OneLine> for Element<'a, Message, Theme, Renderer>
where
    Renderer: text::Renderer<Font = Font> + 'a,
{
    fn from(widget: OneLine) -> Self {
        Element::new(widget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by_chars(shown: &str) -> f32 {
        shown.chars().count() as f32 * 10.0
    }

    #[test]
    fn keeps_text_that_fits() {
        assert_eq!(fit("Short", 50.0, by_chars), "Short");
    }

    #[test]
    fn cuts_to_the_longest_prefix_that_fits_with_an_ellipsis() {
        assert_eq!(fit("The Parallax II", 80.0, by_chars), "The Par…");
        assert_eq!(fit("Lay Your Ghosts", 50.0, by_chars), "Lay…");
    }

    #[test]
    fn handles_tiny_widths_and_multibyte_text() {
        assert_eq!(fit("Hello", 5.0, by_chars), "…");
        assert_eq!(fit("山下達郎の歌", 40.0, by_chars), "山下達…");
    }

    #[test]
    fn layout_key_matches_identical_inputs_and_invalidates_on_change() {
        let key = LayoutKey {
            content: "Imaginal Disk".into(),
            font: Font::DEFAULT,
            size: Pixels(14.0),
            width: Length::Fill,
            available_bits: 180.0_f32.to_bits(),
        };
        assert!(key.matches(
            "Imaginal Disk",
            Font::DEFAULT,
            Pixels(14.0),
            Length::Fill,
            180.0_f32.to_bits(),
        ));
        assert!(!key.matches(
            "Other",
            Font::DEFAULT,
            Pixels(14.0),
            Length::Fill,
            180.0_f32.to_bits(),
        ));
        assert!(!key.matches(
            "Imaginal Disk",
            Font::DEFAULT,
            Pixels(13.0),
            Length::Fill,
            180.0_f32.to_bits(),
        ));
        assert!(!key.matches(
            "Imaginal Disk",
            Font::DEFAULT,
            Pixels(14.0),
            Length::Shrink,
            180.0_f32.to_bits(),
        ));
        assert!(!key.matches(
            "Imaginal Disk",
            Font::DEFAULT,
            Pixels(14.0),
            Length::Fill,
            181.0_f32.to_bits(),
        ));
    }
}
