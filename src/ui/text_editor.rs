//! A copy of iced's multi-line text editor widget, so the app can reach the text layout.
//!
//! Copied from iced_widget 0.14.2 `src/text_editor.rs` (MIT licence, Copyright 2019 Héctor Ramón,
//! Iced contributors). Cargo.toml pins iced and iced_widget to these exact versions. To upgrade:
//! raise both pins, copy the new file over this one, re-apply the blocks marked `ours:`, then
//! run the tests and the app.
//! What changed from upstream:
//! - `Binding`, `KeyPress`, `Status`, `Style`, `Catalog` and `StyleFn` are iced's own, re-exported.
//! - The renderer must use iced's `graphics::text::Editor`, so the layout (`buffer()`) is reachable.
//! - Horizontal scroll: with wrapping off, text, caret, selection and clicks follow the scroll
//!   cosmic-text already keeps on the cursor (upstream ignores it, so long lines were cut off).
//! - `Content::scroll_line` reports the top line and `Content::scroll_to_line` restores it;
//!   `Content::scroll_rows` says where the view sits, for the scroll bar.
//! - `Content::move_to` with no selection drops the one the editor had (upstream keeps it).
//! - A double or triple click selects just the word or line clicked, and a drag from it grows the
//!   selection by whole words or lines (upstream could take the word next to it too, and ignored
//!   the drag).
//! - The wheel and touchpad go to `TextEditor::on_scroll` as they are, and `Content::scroll_by`
//!   scrolls by pixels, sideways too (upstream scrolls whole lines, and never sideways).
//! - Home, Ctrl+Home and the like bring the caret back into view also when it is already there,
//!   and `Content::center_caret` puts a caret that went out of view mid-view.
//! - Paint: `TextEditor::paint` draws runs under the glyphs: find matches, and in review mode the
//!   text suggested edits take out and put in.
//! - Line numbers: with `TextEditor::line_numbers` on, each line's number is drawn in the left
//!   padding, which the caller widens by `gutter_width`, on its first row (wrapped rows get none).
//! - `TextEditor::caret(false)` draws no caret and doesn't light its line's number, for text that
//!   can't be edited (it can still be selected).
use iced::advanced::clipboard::{self, Clipboard};
use iced::advanced::graphics;
use iced::advanced::graphics::text::cosmic_text;
use iced::advanced::input_method;
use iced::advanced::layout::{self, Layout};
use iced::advanced::mouse;
use iced::advanced::renderer;
use iced::advanced::text::editor::Editor as _;
use iced::advanced::text::highlighter::{self, Highlighter};
use iced::advanced::text::{self, LineHeight, Text, Wrapping};
use iced::advanced::widget::{self, Widget, operation};
use iced::advanced::{InputMethod, Shell};
use iced::alignment;
use iced::keyboard;
use iced::time::{Duration, Instant};
use iced::window;
use iced::{
    Color, Element, Event, Length, Padding, Pixels, Point, Rectangle, Size, Vector, border,
};

use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt;
use std::ops;
use std::ops::DerefMut;
use std::sync::Arc;

// ours: word bounds for a double click's selection, as cosmic-text finds them.
use unicode_segmentation::UnicodeSegmentation;
// ours: the palette for the buttons and line numbers, and the width of a character.
use crate::ui::theme::{CHAR_WIDTH_RATIO, MONO, Roles};

pub use iced::advanced::text::editor::{
    Action, Cursor, Edit, Line, LineEnding, Motion, Position, Selection,
};
// ours: iced's own types, so key bindings and styles work unchanged.
pub use iced::widget::text_editor::{Binding, Catalog, KeyPress, Status, Style, StyleFn};

/// A multi-line text input.
#[allow(clippy::type_complexity)] // upstream's field types, kept as they are
pub struct TextEditor<'a, Highlighter, Message, Theme = iced::Theme, Renderer = iced::Renderer>
where
    Highlighter: text::Highlighter,
    Theme: Catalog,
    Renderer: text::Renderer,
{
    id: Option<widget::Id>,
    content: &'a Content<Renderer>,
    placeholder: Option<text::Fragment<'a>>,
    font: Option<Renderer::Font>,
    text_size: Option<Pixels>,
    line_height: LineHeight,
    width: Length,
    height: Length,
    min_height: f32,
    max_height: f32,
    padding: Padding,
    wrapping: Wrapping,
    class: Theme::Class<'a>,
    key_binding: Option<Box<dyn Fn(KeyPress) -> Option<Binding<Message>> + 'a>>,
    on_edit: Option<Box<dyn Fn(Action) -> Message + 'a>>,
    highlighter_settings: Highlighter::Settings,
    highlighter_format: fn(&Highlighter::Highlight, &Theme) -> highlighter::Format<Renderer::Font>,
    last_status: Option<Status>,
    // ours: what is drawn under the text.
    paint: Vec<PaintRun>,
    // ours: draw each line's number left of the text.
    line_numbers: bool,
    show_whitespace: bool,
    // ours: draw the caret (off for text that can't be edited).
    caret: bool,
    // ours: what the wheel or touchpad produces.
    on_scroll: Option<fn(mouse::ScrollDelta) -> Message>,
    // ours: what a right click produces, given where in the window it landed.
    on_right_click: Option<Box<dyn Fn(Point) -> Message + 'a>>,
}

/// ours: one painted range, in the editor's own positions (the column is a byte index).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaintRun {
    pub start: Position,
    pub end: Position,
    /// Its colour, opaque: a fill is drawn see-through.
    pub color: Color,
    pub look: PaintLook,
}

/// ours: how a painted range is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PaintLook {
    /// Text a suggestion takes out: a see-through fill, and a line through it in this colour.
    Removed(Color),
    /// Text a suggestion puts in: a see-through fill.
    Added,
    /// A find match: a fill, and an outline in this colour for the selected one.
    Found { outline: Option<Color> },
    /// A caret at `start` (one of Ctrl+D's other places), in its colour.
    Caret,
}

impl<'a, Message, Theme, Renderer> TextEditor<'a, highlighter::PlainText, Message, Theme, Renderer>
where
    Theme: Catalog,
    Renderer: text::Renderer,
{
    /// Creates new [`TextEditor`] with the given [`Content`].
    pub fn new(content: &'a Content<Renderer>) -> Self {
        Self {
            id: None,
            content,
            placeholder: None,
            font: None,
            text_size: None,
            line_height: LineHeight::default(),
            width: Length::Fill,
            height: Length::Shrink,
            min_height: 0.0,
            max_height: f32::INFINITY,
            padding: Padding::new(5.0),
            wrapping: Wrapping::default(),
            class: <Theme as Catalog>::default(),
            key_binding: None,
            on_edit: None,
            highlighter_settings: (),
            highlighter_format: |_highlight, _theme| highlighter::Format::default(),
            last_status: None,
            paint: Vec::new(),
            line_numbers: false,
            show_whitespace: false,
            caret: true,
            on_scroll: None,
            on_right_click: None,
        }
    }

    /// Sets the [`Id`](widget::Id) of the [`TextEditor`].
    pub fn id(mut self, id: impl Into<widget::Id>) -> Self {
        self.id = Some(id.into());
        self
    }
}

impl<'a, Highlighter, Message, Theme, Renderer>
    TextEditor<'a, Highlighter, Message, Theme, Renderer>
where
    Highlighter: text::Highlighter,
    Theme: Catalog,
    Renderer: text::Renderer,
{
    /// Sets the placeholder of the [`TextEditor`].
    pub fn placeholder(mut self, placeholder: impl text::IntoFragment<'a>) -> Self {
        self.placeholder = Some(placeholder.into_fragment());
        self
    }

    /// Sets the width of the [`TextEditor`].
    pub fn width(mut self, width: impl Into<Pixels>) -> Self {
        self.width = Length::from(width.into());
        self
    }

    /// Sets the height of the [`TextEditor`].
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    /// Sets the minimum height of the [`TextEditor`].
    pub fn min_height(mut self, min_height: impl Into<Pixels>) -> Self {
        self.min_height = min_height.into().0;
        self
    }

    /// Sets the maximum height of the [`TextEditor`].
    pub fn max_height(mut self, max_height: impl Into<Pixels>) -> Self {
        self.max_height = max_height.into().0;
        self
    }

    /// Sets the message that should be produced when some action is performed in
    /// the [`TextEditor`].
    ///
    /// If this method is not called, the [`TextEditor`] will be disabled.
    pub fn on_action(mut self, on_edit: impl Fn(Action) -> Message + 'a) -> Self {
        self.on_edit = Some(Box::new(on_edit));
        self
    }

    /// Sets the [`Font`] of the [`TextEditor`].
    ///
    /// [`Font`]: text::Renderer::Font
    pub fn font(mut self, font: impl Into<Renderer::Font>) -> Self {
        self.font = Some(font.into());
        self
    }

    /// Sets the text size of the [`TextEditor`].
    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.text_size = Some(size.into());
        self
    }

    /// Sets the [`text::LineHeight`] of the [`TextEditor`].
    pub fn line_height(mut self, line_height: impl Into<text::LineHeight>) -> Self {
        self.line_height = line_height.into();
        self
    }

    /// Sets the [`Padding`] of the [`TextEditor`].
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.padding = padding.into();
        self
    }

    /// Sets the [`Wrapping`] strategy of the [`TextEditor`].
    pub fn wrapping(mut self, wrapping: Wrapping) -> Self {
        self.wrapping = wrapping;
        self
    }

    /// Highlights the [`TextEditor`] with the given [`Highlighter`] and
    /// a strategy to turn its highlights into some text format.
    pub fn highlight_with<H: text::Highlighter>(
        self,
        settings: H::Settings,
        to_format: fn(&H::Highlight, &Theme) -> highlighter::Format<Renderer::Font>,
    ) -> TextEditor<'a, H, Message, Theme, Renderer> {
        TextEditor {
            id: self.id,
            content: self.content,
            placeholder: self.placeholder,
            font: self.font,
            text_size: self.text_size,
            line_height: self.line_height,
            width: self.width,
            height: self.height,
            min_height: self.min_height,
            max_height: self.max_height,
            padding: self.padding,
            wrapping: self.wrapping,
            class: self.class,
            key_binding: self.key_binding,
            on_edit: self.on_edit,
            highlighter_settings: settings,
            highlighter_format: to_format,
            last_status: self.last_status,
            paint: self.paint,
            line_numbers: self.line_numbers,
            show_whitespace: self.show_whitespace,
            caret: self.caret,
            on_scroll: self.on_scroll,
            on_right_click: self.on_right_click,
        }
    }

    /// ours: draws these runs under the text.
    pub fn paint(mut self, paint: Vec<PaintRun>) -> Self {
        self.paint = paint;
        self
    }

    /// ours: draws each line's number in the left padding, right-aligned against the text. The
    /// left padding must leave room for them: add `gutter_width` to it.
    pub fn line_numbers(mut self, on: bool) -> Self {
        self.line_numbers = on;
        self
    }

    /// ours: mark spaces and tabs without changing the text or its layout.
    pub fn show_whitespace(mut self, on: bool) -> Self {
        self.show_whitespace = on;
        self
    }

    /// ours: whether to draw the caret and light its line's number; off for text that can't be
    /// edited, so nothing suggests typing there.
    pub fn caret(mut self, shown: bool) -> Self {
        self.caret = shown;
        self
    }

    /// ours: the message the wheel or touchpad makes over the text; without one they do nothing.
    pub fn on_scroll(mut self, on_scroll: fn(mouse::ScrollDelta) -> Message) -> Self {
        self.on_scroll = Some(on_scroll);
        self
    }

    /// ours: the message a right click makes, given the pointer's place in the window. The caret
    /// goes to the click first, unless some text is selected (the menu may act on it).
    pub fn on_right_click(mut self, on_right_click: impl Fn(Point) -> Message + 'a) -> Self {
        self.on_right_click = Some(Box::new(on_right_click));
        self
    }

    /// Sets the closure to produce key bindings on key presses.
    ///
    /// See [`Binding`] for the list of available bindings.
    pub fn key_binding(
        mut self,
        key_binding: impl Fn(KeyPress) -> Option<Binding<Message>> + 'a,
    ) -> Self {
        self.key_binding = Some(Box::new(key_binding));
        self
    }

    /// Sets the style of the [`TextEditor`].
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme, Status) -> Style + 'a) -> Self
    where
        Theme::Class<'a>: From<StyleFn<'a, Theme>>,
    {
        self.class = (Box::new(style) as StyleFn<'a, Theme>).into();
        self
    }

    fn input_method<'b>(
        &self,
        state: &'b State<Highlighter>,
        renderer: &Renderer,
        layout: Layout<'_>,
        horizontal_scroll: f32,
        selection: Selection, // ours: see `selection`
    ) -> InputMethod<&'b str> {
        let Some(Focus {
            is_window_focused: true,
            ..
        }) = &state.focus
        else {
            return InputMethod::Disabled;
        };

        let bounds = layout.bounds();

        let text_bounds = bounds.shrink(self.padding);
        let translation = text_bounds.position() - Point::ORIGIN;

        let cursor = match selection {
            Selection::Caret(position) => position,
            Selection::Range(ranges) => ranges.first().cloned().unwrap_or_default().position(),
        };

        let line_height = self
            .line_height
            .to_absolute(self.text_size.unwrap_or_else(|| renderer.default_size()));

        let position = cursor + translation - Vector::new(horizontal_scroll, 0.0); // ours

        InputMethod::Enabled {
            cursor: Rectangle::new(position, Size::new(1.0, f32::from(line_height))),
            purpose: input_method::Purpose::Normal,
            preedit: state.preedit.as_ref().map(input_method::Preedit::as_ref),
        }
    }
}

/// The content of a [`TextEditor`].
pub struct Content<R = iced::Renderer>(RefCell<Internal<R>>)
where
    R: text::Renderer;

struct Internal<R>
where
    R: text::Renderer,
{
    editor: R::Editor,
    // ours: a top line to scroll to at the next layout, from `Content::scroll_to_line`.
    scroll_to: Option<usize>,
    // ours: how far the view is scrolled past the end of the text, in pixels. cosmic-text stops
    // with the last row at the bottom of its view, so the widget makes that view this much
    // shorter than the text area and leaves the rest empty (see `scroll_past_end`).
    past_end: f32,
    // ours: the first line any edit since the last layout changed, which the highlighter reads
    // again from (a line may open or close a code block for the lines below it). iced's editor
    // keeps only the last edit's, but an undo or an indent can make several edits at once. A new
    // text starts at line 0: the widget's highlighter outlives the text it was reading, and would
    // otherwise carry on from where it stopped in the old one.
    changed_from: Option<usize>,
    // ours: the word or line a double or triple click selected, kept while a drag grows the
    // selection from it by whole words or lines.
    clicked: Option<Clicked>,
    // ours: a key moved the caret to where it already was, so the next layout brings it into view.
    reveal: bool,
    // ours: the next layout puts the caret mid-view if it is out of view.
    center: bool,
    // ours: the next layout leaves the view where it is, although the caret moved.
    hold_view: bool,
}

/// ours: what a double click (a word) or a triple click (a line) selected, from `start` to `end`.
#[derive(Debug, Clone, Copy)]
struct Clicked {
    whole: Whole,
    start: Position,
    end: Position,
}

/// ours: the unit a double click (words) or a triple click (lines) selects in.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Whole {
    Words,
    Lines,
}

impl Whole {
    /// The word or line at `at`, in `line`, that line's text.
    fn around(self, line: &str, at: Position) -> (Position, Position) {
        let range = match self {
            Whole::Words => word_around(line, at.column),
            Whole::Lines => 0..line.len(),
        };
        let on_line = |column| Position { column, ..at };
        (on_line(range.start), on_line(range.end))
    }
}

/// ours: the word byte `at` of `line` is in or touches, the one it starts if it is between two.
/// With no word there, the run of spaces or the sign it is at.
fn word_around(line: &str, at: usize) -> ops::Range<usize> {
    let touching: Vec<_> = line
        .split_word_bound_indices()
        .map(|(start, piece)| start..start + piece.len())
        .filter(|piece| piece.start <= at && at <= piece.end)
        .collect();
    let is_word = |piece: &&ops::Range<usize>| {
        line[(*piece).clone()].contains(|c: char| c.is_alphanumeric() || c == '_')
    };
    let word = touching.iter().rev().find(is_word);
    word.or(touching.last()).cloned().unwrap_or(at..at)
}

// ours: creating one sets iced's font (see `with_text`).
impl<R> Content<R>
where
    R: text::Renderer<Font = iced::Font>,
{
    /// Creates an empty [`Content`].
    pub fn new() -> Self {
        Self::with_text("")
    }

    /// Creates a [`Content`] with the given text.
    pub fn with_text(text: &str) -> Self {
        // ours: cosmic-text shapes (works out the glyphs of) every line down to the bottom of
        // the view, and an editor with no size yet has no bottom: iced's `with_text`, and then
        // the first layout, each shaped the whole text (most of a second each for 1 MB). Given
        // a size first, it shapes only the lines in view. The text goes in a hundred lines at a
        // time, as cosmic-text puts each pasted line in front of the ones pasted before it,
        // which in one big paste takes time growing with the square of the lines.
        let mut editor = R::Editor::with_text("");
        editor.update(
            // As wide as can be, so nothing wraps before the first layout gives the real width.
            Size::new(f32::MAX, 1.0),
            MONO,
            Pixels(1.0),
            LineHeight::default(),
            Wrapping::default(),
            &mut highlighter::PlainText::new(&()),
        );
        let mut start = 0;
        let ends = text
            .match_indices('\n')
            .map(|(at, _)| at + 1)
            .skip(99)
            .step_by(100);
        for end in ends.chain([text.len()]) {
            if end > start {
                let piece = Arc::new(text[start..end].to_string());
                editor.perform(Action::Edit(Edit::Paste(piece)));
            }
            start = end;
        }
        editor.perform(Action::Move(Motion::DocumentStart));
        Self(RefCell::new(Internal {
            editor,
            scroll_to: None,
            past_end: 0.0,
            changed_from: Some(0),
            clicked: None,
            reveal: false,
            center: false,
            hold_view: false,
        }))
    }
}

impl<R> Content<R>
where
    R: text::Renderer,
{
    /// Moves the current cursor to reflect the given one.
    pub fn move_to(&mut self, cursor: Cursor) {
        let internal = self.0.get_mut();

        // ours: iced keeps the old selection when `cursor` has none. Moving left ends it, so a
        // cursor read with `cursor()` can always be put back as it was.
        if cursor.selection.is_none() {
            internal.editor.perform(Action::Move(Motion::Left));
        }
        internal.editor.move_to(cursor);
        internal.clicked = None;
    }

    /// Returns the current cursor position of the [`Content`].
    pub fn cursor(&self) -> Cursor {
        self.0.borrow().editor.cursor()
    }

    /// Returns the amount of lines of the [`Content`].
    pub fn line_count(&self) -> usize {
        self.0.borrow().editor.line_count()
    }

    /// Returns the text of the line at the given index, if it exists.
    pub fn line(&self, index: usize) -> Option<Line<'_>> {
        let internal = self.0.borrow();
        let line = internal.editor.line(index)?;

        Some(Line {
            text: Cow::Owned(line.text.into_owned()),
            ending: line.ending,
        })
    }

    /// Returns an iterator of the text of the lines in the [`Content`].
    pub fn lines(&self) -> impl Iterator<Item = Line<'_>> {
        (0..)
            .map(|i| self.line(i))
            .take_while(Option::is_some)
            .flatten()
    }

    /// Returns the text of the [`Content`].
    pub fn text(&self) -> String {
        let mut contents = String::new();
        let mut lines = self.lines().peekable();

        while let Some(line) = lines.next() {
            contents.push_str(&line.text);

            if lines.peek().is_some() {
                contents.push_str(if line.ending == LineEnding::None {
                    LineEnding::default().as_str()
                } else {
                    line.ending.as_str()
                });
            }
        }

        contents
    }

    /// Returns the selected text of the [`Content`].
    pub fn selection(&self) -> Option<String> {
        self.0.borrow().editor.copy()
    }

    /// Returns the kind of [`LineEnding`] used for separating lines in the [`Content`].
    pub fn line_ending(&self) -> Option<LineEnding> {
        Some(self.line(0)?.ending)
    }

    /// Returns whether or not the the [`Content`] is empty.
    pub fn is_empty(&self) -> bool {
        self.0.borrow().editor.is_empty()
    }
}

// ours: reading and restoring the scroll position.
impl<R> Content<R>
where
    R: text::Renderer<Editor = graphics::text::Editor>,
{
    /// Performs an [`Action`] on the [`Content`].
    pub fn perform(&mut self, action: Action) {
        // ours: scrolling is all in pixels, so it can go past the end of the text.
        if let Action::Scroll { lines } = action {
            let row = self.0.borrow().editor.buffer().metrics().line_height;
            self.scroll_by(Vector::new(0.0, lines as f32 * row));
            return;
        }
        let internal = self.0.get_mut();

        // ours: a double or triple click selects the word or line, and a drag from it grows the
        // selection to the whole words or lines it reaches. A line's end can be far off to the
        // side or below, so selecting lines leaves the view alone.
        let whole = match action {
            Action::SelectWord => Some(Whole::Words),
            Action::SelectLine => Some(Whole::Lines),
            _ => None,
        };
        let line_text = |editor: &R::Editor, line| {
            let line = editor.line(line);
            line.map_or(String::new(), |line| line.text.into_owned())
        };
        if let Some(whole) = whole {
            let at = internal.editor.cursor().position;
            let (start, end) = whole.around(&line_text(&internal.editor, at.line), at);
            internal.editor.move_to(Cursor {
                position: end,
                selection: (start != end).then_some(start),
            });
            internal.clicked = Some(Clicked { whole, start, end });
            internal.hold_view = whole == Whole::Lines;
            return;
        }
        if let (Action::Drag(_), Some(clicked)) = (&action, internal.clicked) {
            internal.editor.perform(action);
            let at = internal.editor.cursor().position;
            let line = line_text(&internal.editor, at.line);
            let (start, end) = clicked.whole.around(&line, at);
            let key = |at: Position| (at.line, at.column);
            let (position, anchor) = match key(start) < key(clicked.start) {
                true => (start, clicked.end),
                false if key(end) > key(clicked.end) => (end, clicked.start),
                false => (clicked.end, clicked.start),
            };
            if position != anchor {
                internal.editor.move_to(Cursor {
                    position,
                    selection: Some(anchor),
                });
            }
            internal.hold_view = clicked.whole == Whole::Lines;
            return;
        }
        internal.clicked = None;

        // ours: the first line an edit changes is the top of the selection, or the line the
        // caret lands on (Backspace at a line's start joins it to the one above).
        let before = internal.editor.cursor();
        let edit = action.is_edit();
        let motion = matches!(action, Action::Move(_) | Action::Select(_));
        internal.editor.perform(action);
        let caret = internal.editor.cursor().position;
        internal.reveal |= motion && caret == before.position;
        if edit {
            let anchor = before.selection.unwrap_or(before.position);
            let first = before.position.line.min(anchor.line).min(caret.line);
            internal.changed_from = Some(internal.changed_from.map_or(first, |l| l.min(first)));
        }
    }

    /// Scrolls by this many pixels, down past the end of the text too (see `scroll_past_end`).
    /// Sideways it goes as far as the longest line in view, with wrapping off.
    pub fn scroll_by(&mut self, by: Vector) {
        let internal = self.0.get_mut();
        let buffer = internal.editor.buffer();
        let mut scroll = buffer.scroll();
        scroll.vertical += scroll_past_end(buffer, &mut internal.past_end, by.y);
        if buffer.wrap() == cosmic_text::Wrap::None && by.x != 0.0 {
            let longest = buffer.layout_runs().map(|row| row.line_w);
            let room = longest.fold(0.0, f32::max) - buffer.size().0.unwrap_or(0.0);
            let furthest = room.max(scroll.horizontal);
            scroll.horizontal = (scroll.horizontal + by.x).clamp(0.0, furthest);
        }
        internal.editor.set_scroll(scroll);
    }

    /// Puts the caret's row in the middle of the view at the next layout, unless it is in view
    /// already: for a jump, so there is text to read on both sides of where it lands.
    pub fn center_caret(&mut self) {
        self.0.get_mut().center = true;
    }

    /// The line (paragraph) at the top of the view.
    pub fn scroll_line(&self) -> usize {
        self.0.borrow().editor.buffer().scroll().line
    }

    /// Scrolls so `line` is at the top of the view, at the next layout (it needs the text's
    /// layout, which the widget makes).
    pub fn scroll_to_line(&mut self, line: usize) {
        self.0.get_mut().scroll_to = Some(line);
    }

    /// Where the view sits, for the scroll bar: its top row, the rows it shows and the rows in
    /// the whole text. cosmic-text lays out only lines it has shown, so a line it hasn't is
    /// counted by estimate (see `estimated_rows`) until it comes into view and has its real rows.
    pub fn scroll_rows(&self) -> ScrollRows {
        let internal = self.0.borrow();
        let buffer = internal.editor.buffer();
        let row_height = buffer.metrics().line_height;
        // The monospace font makes the width of a row in characters a plain division.
        let columns = match (buffer.wrap(), buffer.size().0) {
            (cosmic_text::Wrap::None, _) | (_, None) => None,
            (_, Some(width)) => {
                Some((width / (buffer.metrics().font_size * CHAR_WIDTH_RATIO)) as usize)
            }
        };
        let rows = |line: &cosmic_text::BufferLine| match line.layout_opt() {
            Some(layout) => layout.len(),
            None => estimated_rows(line.text(), columns),
        };
        let scroll = buffer.scroll();
        let above: usize = buffer.lines.iter().take(scroll.line).map(rows).sum();
        ScrollRows {
            top: above as f32 + scroll.vertical / row_height,
            shown: buffer.size().1.unwrap_or(0.0) / row_height,
            total: buffer.lines.iter().map(rows).sum::<usize>() as f32,
        }
    }
}

/// ours: the rows a line not laid out yet will take: its characters over the characters a row
/// holds, rounded up, and at least one. Wrapping at word ends can take a row more; the real count
/// replaces this once the line is shown. `None` columns (no wrapping, or no width yet) is one row.
fn estimated_rows(line: &str, columns: Option<usize>) -> usize {
    match columns {
        Some(columns) => line.chars().count().div_ceil(columns.max(1)).max(1),
        None => 1,
    }
}

/// ours: where the view sits in the text, in rows (`Content::scroll_rows`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollRows {
    pub top: f32,
    pub shown: f32,
    pub total: f32,
}

/// ours: how far the text runs on below the view (less than nothing when it ends above the
/// view's bottom), or nothing when it has lines down there that were never laid out.
fn below_view(buffer: &cosmic_text::Buffer) -> Option<f32> {
    let scroll = buffer.scroll();
    let mut rows = 0;
    for line in buffer.lines.iter().skip(scroll.line) {
        rows += line.layout_opt()?.len();
    }
    Some(rows as f32 * buffer.metrics().line_height - scroll.vertical - buffer.size().1?)
}

/// ours: scrolling past the end of the text, so its last lines needn't sit on the editor's
/// bottom edge. Takes a scroll of `down` pixels and returns the pixels left for cosmic-text.
/// Down, with the last row at the bottom of the view, the room `past_end` opens instead,
/// until the text ends halfway up the editor: the view gets shorter, and cosmic-text scrolls
/// as far to keep the last row at its bottom. Up, that room closes by as much as cosmic-text
/// scrolls, which is as much as the view grows by.
fn scroll_past_end(buffer: &cosmic_text::Buffer, past_end: &mut f32, down: f32) -> f32 {
    if down < 0.0 {
        *past_end = (*past_end + down).max(0.0);
        down
    } else if below_view(buffer).is_some_and(|below| below.abs() < 0.5) {
        let row = buffer.metrics().line_height;
        let editor_height = buffer.size().1.unwrap_or(0.0) + *past_end;
        let most = (editor_height / 2.0 / row).floor() * row;
        let opened = down.min(most - *past_end).max(0.0);
        *past_end += opened;
        opened
    } else {
        down
    }
}

/// ours: iced's `selection()`, without its crash. iced finds the caret's place in its line's
/// layout, which colouring a line drops and only lines in view get back. So colouring lines above
/// the view with the caret up there (a theme change, or a first frame drawn already scrolled
/// down) crashed the app. A caret out of view has nothing to draw.
fn selection(editor: &graphics::text::Editor) -> Selection {
    let cursor = editor.cursor();
    let laid_out = editor
        .buffer()
        .lines
        .get(cursor.position.line)
        .is_some_and(|line| line.layout_opt().is_some());
    match cursor.selection.is_none() && !laid_out {
        true => Selection::Range(Vec::new()),
        false => editor.selection(),
    }
}

/// ours: how far long lines are scrolled sideways. cosmic-text keeps this on the cursor, but iced
/// draws and hit-tests without it. With wrapping on it stays at zero.
fn horizontal_scroll(editor: &graphics::text::Editor, wrapping: Wrapping) -> f32 {
    if wrapping == Wrapping::None {
        editor.buffer().scroll().horizontal
    } else {
        0.0
    }
}

// ours: drawing suggestions and find matches.
/// Over either theme's background, this keeps `fg` above 5:1 on a suggestion's red or green.
const DIFF_ALPHA: f32 = 0.3;
const FOUND_ALPHA: f32 = 0.24;
const PAINT_RADIUS: f32 = 3.0;

/// ours: the top and height of a row's text box: like a CSS inline background, the text's box,
/// not the whole (tall) line.
fn text_box(
    row: &cosmic_text::LayoutRun<'_>,
    text_bounds: Rectangle,
    text_size: f32,
) -> (f32, f32) {
    let height = (text_size * 1.25 + 2.0).min(row.line_height);
    (
        text_bounds.y + row.line_top + (row.line_height - height) / 2.0,
        height,
    )
}

/// ours: draws `paint` on the visible rows only.
fn draw_paint<R: renderer::Renderer>(
    renderer: &mut R,
    buffer: &cosmic_text::Buffer,
    paint: &[PaintRun],
    text_bounds: Rectangle,
    scroll_x: f32,
    text_size: f32,
) {
    // Fill a rectangle clipped to the text area, its sides on whole pixels: tiny-skia drew a
    // partly covered pixel column brighter, a red sliver at the start of a removed line when line
    // numbers moved the text off a whole pixel.
    let mut fill = |rect: Rectangle, radius: border::Radius, color: Color| {
        if let Some(bounds) = text_bounds.intersection(&rect) {
            let (left, right) = (bounds.x.round(), (bounds.x + bounds.width).round());
            let bounds = Rectangle {
                x: left,
                width: right - left,
                ..bounds
            };
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: border::rounded(radius),
                    ..renderer::Quad::default()
                },
                color,
            );
        }
    };
    let square = border::Radius::default();
    for row in buffer.layout_runs() {
        let (top, box_height) = text_box(&row, text_bounds, text_size);
        for run in paint {
            if run.start.line > row.line_i || run.end.line < row.line_i {
                continue;
            }
            if run.look == PaintLook::Caret {
                if let Some(x) = caret_x(&row, run.start) {
                    let x = text_bounds.x + x - scroll_x;
                    let caret = Rectangle::new(Point::new(x, top), Size::new(1.0, box_height));
                    fill(caret, square, run.color);
                }
                continue;
            }
            let start = cosmic_text::Cursor::new(run.start.line, run.start.column);
            let end = cosmic_text::Cursor::new(run.end.line, run.end.column);
            let Some((x, width)) = row.highlight(start, end).filter(|(_, width)| *width > 0.0)
            else {
                continue;
            };
            let x = text_bounds.x + x - scroll_x;
            match run.look {
                PaintLook::Caret => {}
                PaintLook::Found { outline: color } => {
                    let outline = Rectangle::new(Point::new(x, top), Size::new(width, box_height));
                    let lit = run.color.scale_alpha(FOUND_ALPHA);
                    fill(outline, border::Radius::new(PAINT_RADIUS), lit);
                    let Some(color) = color else { continue };
                    let sides = [
                        Rectangle::new(outline.position(), Size::new(outline.width, 1.0)),
                        Rectangle::new(
                            Point::new(outline.x, outline.y + outline.height - 1.0),
                            Size::new(outline.width, 1.0),
                        ),
                        Rectangle::new(outline.position(), Size::new(1.0, outline.height)),
                        Rectangle::new(
                            Point::new(outline.x + outline.width - 1.0, outline.y),
                            Size::new(1.0, outline.height),
                        ),
                    ];
                    for side in sides {
                        fill(side, square, color);
                    }
                }
                PaintLook::Removed(_) | PaintLook::Added => {
                    let tint = Rectangle::new(Point::new(x, top), Size::new(width, box_height));
                    fill(tint, square, run.color.scale_alpha(DIFF_ALPHA));
                    if let PaintLook::Removed(color) = run.look {
                        let y = text_bounds.y + row.line_y - text_size * 0.3;
                        let line = Rectangle::new(Point::new(x, y), Size::new(width, 1.0));
                        fill(line, square, color);
                    }
                }
            }
        }
    }
}

/// ours: whether the whole of the caret's row is in view.
fn caret_in_view(editor: &graphics::text::Editor) -> bool {
    let caret = editor.cursor().position;
    let buffer = editor.buffer();
    let height = buffer.size().1.unwrap_or(f32::MAX);
    buffer
        .layout_runs()
        .filter(|row| caret_x(row, caret).is_some())
        .last()
        .is_some_and(|row| row.line_top >= 0.0 && row.line_top + row.line_height <= height)
}

/// ours: how far along `row` a caret at `at` sits, if it's on that row: before the glyph starting
/// there, or after the row's last glyph.
fn caret_x(row: &cosmic_text::LayoutRun<'_>, at: Position) -> Option<f32> {
    if row.line_i != at.line {
        return None;
    }
    let Some(last) = row.glyphs.last() else {
        return (at.column == 0).then_some(0.0);
    };
    match row.glyphs.iter().find(|glyph| glyph.end > at.column) {
        Some(glyph) if glyph.start <= at.column => Some(glyph.x),
        _ if last.end == at.column => Some(last.x + last.w),
        _ => None,
    }
}

// ours: line numbers, vim's `set number`.
/// The gap between a line's number and its text, in characters.
const GUTTER_GAP: f32 = 2.0;

/// The room line numbers take left of the text: the widest number, then the gap.
pub fn gutter_width(line_count: usize, text_size: f32) -> f32 {
    let digits = line_count.max(1).to_string().len() as f32;
    (digits + GUTTER_GAP) * text_size * CHAR_WIDTH_RATIO
}

impl<Renderer> Clone for Content<Renderer>
where
    Renderer: text::Renderer<Font = iced::Font>,
{
    fn clone(&self) -> Self {
        Self::with_text(&self.text())
    }
}

impl<Renderer> Default for Content<Renderer>
where
    Renderer: text::Renderer<Font = iced::Font>,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<Renderer> fmt::Debug for Content<Renderer>
where
    Renderer: text::Renderer,
    Renderer::Editor: fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let internal = self.0.borrow();

        f.debug_struct("Content")
            .field("editor", &internal.editor)
            .finish()
    }
}

/// The state of a [`TextEditor`].
#[derive(Debug)]
pub struct State<Highlighter: text::Highlighter> {
    focus: Option<Focus>,
    preedit: Option<input_method::Preedit>,
    last_click: Option<mouse::Click>,
    drag_click: Option<mouse::click::Kind>,
    // ours: while a drag is held past the top or bottom edge, how far past it is (negative above)
    // and the nearest point inside, so the view can keep scrolling while the pointer sits still.
    edge_drag: Option<(f32, Point)>,
    partial_scroll: f32,
    last_theme: RefCell<Option<String>>,
    highlighter: RefCell<Highlighter>,
    highlighter_settings: Highlighter::Settings,
    highlighter_format_address: usize,
    // ours: flips every frame drawn while scrolled sideways (see `draw`).
    repaint_flip: std::cell::Cell<bool>,
}

#[derive(Debug, Clone)]
struct Focus {
    updated_at: Instant,
    now: Instant,
    is_window_focused: bool,
}

impl Focus {
    const CURSOR_BLINK_INTERVAL_MILLIS: u128 = 500;

    fn now() -> Self {
        let now = Instant::now();

        Self {
            updated_at: now,
            now,
            is_window_focused: true,
        }
    }

    fn is_cursor_visible(&self) -> bool {
        self.is_window_focused
            && ((self.now - self.updated_at).as_millis() / Self::CURSOR_BLINK_INTERVAL_MILLIS)
                .is_multiple_of(2)
    }
}

impl<Highlighter: text::Highlighter> operation::Focusable for State<Highlighter> {
    fn is_focused(&self) -> bool {
        self.focus.is_some()
    }

    fn focus(&mut self) {
        self.focus = Some(Focus::now());
    }

    fn unfocus(&mut self) {
        self.focus = None;
    }
}

// ours: iced's own editor, so its text layout (`buffer()`) can be read, and iced's own theme,
// so the suggestion buttons can use the palette roles.
impl<Highlighter, Message, Renderer> Widget<Message, iced::Theme, Renderer>
    for TextEditor<'_, Highlighter, Message, iced::Theme, Renderer>
where
    Highlighter: text::Highlighter,
    Renderer: text::Renderer<Editor = graphics::text::Editor, Font = iced::Font>,
{
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State<Highlighter>>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State {
            focus: None,
            preedit: None,
            last_click: None,
            drag_click: None,
            edge_drag: None,
            partial_scroll: 0.0,
            last_theme: RefCell::default(),
            highlighter: RefCell::new(Highlighter::new(&self.highlighter_settings)),
            highlighter_settings: self.highlighter_settings.clone(),
            highlighter_format_address: self.highlighter_format as usize,
            repaint_flip: std::cell::Cell::new(false),
        })
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let mut internal = self.content.0.borrow_mut();
        // A plain `&mut`, so its fields can be borrowed apart.
        let internal = &mut *internal;
        let state = tree.state.downcast_mut::<State<Highlighter>>();

        if state.highlighter_format_address != self.highlighter_format as usize {
            state.highlighter.borrow_mut().change_line(0);

            state.highlighter_format_address = self.highlighter_format as usize;
        }

        if state.highlighter_settings != self.highlighter_settings {
            state
                .highlighter
                .borrow_mut()
                .update(&self.highlighter_settings);

            state.highlighter_settings = self.highlighter_settings.clone();
        }

        // ours: read again from the first line edited since the last layout (line 0 of a new
        // text).
        if let Some(line) = internal.changed_from.take() {
            state.highlighter.borrow_mut().change_line(line);
        }

        let limits = limits
            .width(self.width)
            .height(self.height)
            .min_height(self.min_height)
            .max_height(self.max_height);

        // ours: a smaller editor (a tiling window manager giving half the window away, the
        // assistant pane opening, bigger text) can leave the caret's row outside the view, where
        // it stayed until a key was typed. cosmic-text scrolls to the caret only once it has
        // moved, so the caret goes away and back, which leaves the selection as it is.
        let lay_out = |editor: &mut graphics::text::Editor, past_end: f32| {
            let text_area = limits.shrink(self.padding).max();
            editor.update(
                Size::new(text_area.width, (text_area.height - past_end).max(0.0)),
                self.font.unwrap_or_else(|| renderer.default_font()),
                self.text_size.unwrap_or_else(|| renderer.default_size()),
                self.line_height,
                self.wrapping,
                state.highlighter.borrow_mut().deref_mut(),
            );
        };
        let caret_was_in_view = caret_in_view(&internal.editor);
        // ours: a jump (`center`) or a key pressed with the caret already where it goes
        // (`reveal`) brings the caret into view too.
        let center = std::mem::take(&mut internal.center);
        let reveal = std::mem::take(&mut internal.reveal) || center;
        let held =
            std::mem::take(&mut internal.hold_view).then(|| internal.editor.buffer().scroll());
        lay_out(&mut internal.editor, internal.past_end);
        if let Some(scroll) = held {
            internal.editor.set_scroll(scroll);
            lay_out(&mut internal.editor, internal.past_end);
        }
        // ours: the room past the end of the text closes by as much as the text now runs on
        // below the view (lines added above the end, the caret gone up the text, a smaller
        // window), and all the way when the end is far off.
        if internal.past_end > 0.0 {
            let below = below_view(internal.editor.buffer()).unwrap_or(f32::MAX);
            if below > 0.5 {
                internal.past_end = (internal.past_end - below).max(0.0);
                lay_out(&mut internal.editor, internal.past_end);
            }
        }
        let past_end = internal.past_end;
        if (caret_was_in_view || reveal) && held.is_none() && !caret_in_view(&internal.editor) {
            let caret = internal.editor.cursor().position;
            let away = Position {
                column: caret.column + 1,
                ..caret
            };
            for position in [away, caret] {
                internal.editor.move_to(Cursor {
                    position,
                    selection: None,
                });
            }
            lay_out(&mut internal.editor, past_end);
        }

        if center && !caret_was_in_view {
            let buffer = internal.editor.buffer();
            let caret = internal.editor.cursor().position;
            let row = buffer
                .layout_runs()
                .find(|row| caret_x(row, caret).is_some());
            if let (Some(row), Some(height)) = (row, buffer.size().1) {
                let rows = (row.line_top - height / 2.0) / row.line_height;
                let mut scroll = buffer.scroll();
                scroll.vertical += rows.round() * row.line_height;
                internal.editor.set_scroll(scroll);
                lay_out(&mut internal.editor, past_end);
            }
        }

        // ours: a saved top line is restored once the text has a layout. Scrolling far up
        // makes cosmic-text lay out every line above on its way to the top; from there the
        // visual lines down to `top` can be counted exactly. The caret is drawn from its line's
        // layout, which only lines in view are sure to keep, so if the saved top would leave
        // the cursor out of view (a smaller window, say), the cursor's line goes at the top.
        if let Some(saved_top) = internal.scroll_to.take() {
            let update = |editor: &mut graphics::text::Editor, lines| {
                editor.perform(Action::Scroll { lines });
                lay_out(editor, past_end);
            };
            let cursor_line = internal.editor.cursor().position.line;
            for top in [saved_top, cursor_line] {
                update(&mut internal.editor, -1_000_000);
                let buffer = internal.editor.buffer();
                let top = top.min(buffer.lines.len().saturating_sub(1));
                let lines: usize = buffer.lines[..top]
                    .iter()
                    .map(|line| line.layout_opt().map_or(1, Vec::len))
                    .sum();
                update(&mut internal.editor, lines as i32);
                let buffer = internal.editor.buffer();
                if buffer.layout_runs().any(|run| run.line_i == cursor_line) {
                    break;
                }
            }
        }

        match self.height {
            Length::Fill | Length::FillPortion(_) | Length::Fixed(_) => {
                layout::Node::new(limits.max())
            }
            Length::Shrink => {
                let min_bounds = internal.editor.min_bounds();

                layout::Node::new(
                    limits
                        .height(min_bounds.height)
                        .max()
                        .expand(Size::new(0.0, self.padding.y())),
                )
            }
        }
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let Some(on_edit) = self.on_edit.as_ref() else {
            return;
        };

        let state = tree.state.downcast_mut::<State<Highlighter>>();
        let is_redraw = matches!(event, Event::Window(window::Event::RedrawRequested(_now)),);

        match event {
            Event::Window(window::Event::Unfocused) => {
                if let Some(focus) = &mut state.focus {
                    focus.is_window_focused = false;
                }
            }
            Event::Window(window::Event::Focused) => {
                if let Some(focus) = &mut state.focus {
                    focus.is_window_focused = true;
                    focus.updated_at = Instant::now();

                    shell.request_redraw();
                }
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                if let Some(focus) = &mut state.focus
                    && focus.is_window_focused
                {
                    focus.now = *now;

                    let millis_until_redraw = Focus::CURSOR_BLINK_INTERVAL_MILLIS
                        - (focus.now - focus.updated_at).as_millis()
                            % Focus::CURSOR_BLINK_INTERVAL_MILLIS;

                    shell.request_redraw_at(
                        focus.now + Duration::from_millis(millis_until_redraw as u64),
                    );
                }
            }
            _ => {}
        }

        // ours: a drag held past the top or bottom edge scrolls the view a little on every frame
        // and extends the selection to the line now at that edge, even when the pointer is still.
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            match (state.drag_click, state.edge_drag) {
                (Some(_), Some((past, point))) => {
                    let lines = state.partial_scroll + edge_scroll_lines(past);
                    state.partial_scroll = lines.fract();
                    if lines as i32 != 0 {
                        let scrolled = Vector::new(
                            horizontal_scroll(&self.content.0.borrow().editor, self.wrapping),
                            0.0,
                        );
                        shell.publish(on_edit(Action::Scroll {
                            lines: lines as i32,
                        }));
                        shell.publish(on_edit(Action::Drag(point + scrolled)));
                    }
                    shell.request_redraw_at(*now + EDGE_SCROLL_TICK);
                }
                _ => state.edge_drag = None,
            }
        }

        // ours: a right click gives the app a place for its menu.
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) = event
            && let Some(on_right_click) = &self.on_right_click
            && let Some(inside) = cursor.position_in(layout.bounds())
            && let Some(window_point) = cursor.position()
        {
            state.focus = Some(Focus::now());
            if self.content.selection().is_none() {
                let scrolled = Vector::new(
                    horizontal_scroll(&self.content.0.borrow().editor, self.wrapping),
                    0.0,
                );
                let at = inside - Vector::new(self.padding.left, self.padding.top) + scrolled;
                shell.publish(on_edit(Action::Click(at)));
            }
            shell.publish(on_right_click(window_point));
            shell.capture_event();
            return;
        }

        if let Some(update) = Update::from_event(
            event,
            state,
            layout.bounds(),
            self.padding,
            cursor,
            self.key_binding.as_deref(),
        ) {
            // ours: clicks land on the text as drawn, scrolled sideways.
            let scrolled = Vector::new(
                horizontal_scroll(&self.content.0.borrow().editor, self.wrapping),
                0.0,
            );
            match update {
                Update::Click(click) => {
                    let action = match click.kind() {
                        mouse::click::Kind::Single => Action::Click(click.position() + scrolled),
                        mouse::click::Kind::Double => Action::SelectWord,
                        mouse::click::Kind::Triple => Action::SelectLine,
                    };

                    state.focus = Some(Focus::now());
                    state.last_click = Some(click);
                    state.drag_click = Some(click.kind());

                    shell.publish(on_edit(action));
                    shell.capture_event();
                }
                Update::Drag(mut position) => {
                    // ours: past the top or bottom edge the drag goes on at the edge, and the
                    // view scrolls (see the frame tick above).
                    let text_height = (layout.bounds().height - self.padding.y()).max(0.0);
                    let clamped = position.y.clamp(0.0, text_height);
                    let past = position.y - clamped;
                    position.y = clamped;
                    state.edge_drag = (past != 0.0).then_some((past, position));
                    if past != 0.0 {
                        shell.request_redraw();
                    }
                    shell.publish(on_edit(Action::Drag(position + scrolled)));
                }
                Update::Release => {
                    // ours: what the mouse just selected goes to the primary selection, which
                    // a middle click pastes from on Linux (other OSes have none, and the write
                    // does nothing there). Only for a click that began in this editor.
                    if state.drag_click.take().is_some()
                        && let Some(selection) = self.content.selection()
                    {
                        clipboard.write(clipboard::Kind::Primary, selection);
                    }
                    state.edge_drag = None;
                }
                // ours: a middle click puts the caret where it lands and pastes the primary
                // selection there, as Linux apps do. Elsewhere there is nothing to read.
                Update::PastePrimary(position) => {
                    if let Some(contents) = clipboard.read(clipboard::Kind::Primary) {
                        state.focus = Some(Focus::now());
                        shell.publish(on_edit(Action::Click(position + scrolled)));
                        shell.publish(on_edit(Action::Edit(Edit::Paste(Arc::new(contents)))));
                        shell.capture_event();
                    }
                }
                // ours: the app turns the wheel into pixels, as it knows the screen's scale.
                Update::Scroll(delta) => {
                    if let Some(on_scroll) = self.on_scroll {
                        shell.publish(on_scroll(delta));
                        shell.capture_event();
                    }
                }
                Update::InputMethod(update) => match update {
                    Ime::Toggle(is_open) => {
                        state.preedit = is_open.then(input_method::Preedit::new);

                        shell.request_redraw();
                    }
                    Ime::Preedit { content, selection } => {
                        state.preedit = Some(input_method::Preedit {
                            content,
                            selection,
                            text_size: self.text_size,
                        });

                        shell.request_redraw();
                    }
                    Ime::Commit(text) => {
                        shell.publish(on_edit(Action::Edit(Edit::Paste(Arc::new(text)))));
                    }
                },
                Update::Binding(binding) => {
                    fn apply_binding<H: text::Highlighter, R: text::Renderer, Message>(
                        binding: Binding<Message>,
                        content: &Content<R>,
                        state: &mut State<H>,
                        on_edit: &dyn Fn(Action) -> Message,
                        clipboard: &mut dyn Clipboard,
                        shell: &mut Shell<'_, Message>,
                    ) {
                        let mut publish = |action| shell.publish(on_edit(action));

                        match binding {
                            Binding::Unfocus => {
                                state.focus = None;
                                state.drag_click = None;
                                state.edge_drag = None;
                            }
                            Binding::Copy => {
                                if let Some(selection) = content.selection() {
                                    clipboard.write(clipboard::Kind::Standard, selection);
                                }
                            }
                            Binding::Cut => {
                                if let Some(selection) = content.selection() {
                                    clipboard.write(clipboard::Kind::Standard, selection);

                                    publish(Action::Edit(Edit::Delete));
                                }
                            }
                            Binding::Paste => {
                                if let Some(contents) = clipboard.read(clipboard::Kind::Standard) {
                                    publish(Action::Edit(Edit::Paste(Arc::new(contents))));
                                }
                            }
                            Binding::Move(motion) => {
                                publish(Action::Move(motion));
                            }
                            Binding::Select(motion) => {
                                publish(Action::Select(motion));
                            }
                            Binding::SelectWord => {
                                publish(Action::SelectWord);
                            }
                            Binding::SelectLine => {
                                publish(Action::SelectLine);
                            }
                            Binding::SelectAll => {
                                publish(Action::SelectAll);
                            }
                            Binding::Insert(c) => {
                                publish(Action::Edit(Edit::Insert(c)));
                            }
                            Binding::Enter => {
                                publish(Action::Edit(Edit::Enter));
                            }
                            Binding::Backspace => {
                                publish(Action::Edit(Edit::Backspace));
                            }
                            Binding::Delete => {
                                publish(Action::Edit(Edit::Delete));
                            }
                            Binding::Sequence(sequence) => {
                                for binding in sequence {
                                    apply_binding(
                                        binding, content, state, on_edit, clipboard, shell,
                                    );
                                }
                            }
                            Binding::Custom(message) => {
                                shell.publish(message);
                            }
                        }
                    }

                    if !matches!(binding, Binding::Unfocus) {
                        shell.capture_event();
                    }

                    apply_binding(binding, self.content, state, on_edit, clipboard, shell);

                    if let Some(focus) = &mut state.focus {
                        focus.updated_at = Instant::now();
                    }
                }
            }
        }

        let status = {
            let is_disabled = self.on_edit.is_none();
            let is_hovered = cursor.is_over(layout.bounds());

            if is_disabled {
                Status::Disabled
            } else if state.focus.is_some() {
                Status::Focused { is_hovered }
            } else if is_hovered {
                Status::Hovered
            } else {
                Status::Active
            }
        };

        if is_redraw {
            self.last_status = Some(status);

            // ours: the sideways scroll, and the selection without its crash.
            let internal = self.content.0.borrow();
            let horizontal_scroll = horizontal_scroll(&internal.editor, self.wrapping);
            let selection = selection(&internal.editor);
            drop(internal);
            shell.request_input_method(&self.input_method(
                state,
                renderer,
                layout,
                horizontal_scroll,
                selection,
            ));
        } else if self
            .last_status
            .is_some_and(|last_status| status != last_status)
        {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut Renderer,
        theme: &iced::Theme,
        _defaults: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();

        let mut internal = self.content.0.borrow_mut();
        let state = tree.state.downcast_ref::<State<Highlighter>>();

        let font = self.font.unwrap_or_else(|| renderer.default_font());

        let theme_name = iced::theme::Base::name(theme); // ours: the theme is iced's own

        if state
            .last_theme
            .borrow()
            .as_ref()
            .is_none_or(|last_theme| last_theme != theme_name)
        {
            state.highlighter.borrow_mut().change_line(0);
            let _ = state.last_theme.borrow_mut().replace(theme_name.to_owned());
        }

        internal.editor.highlight(
            font,
            state.highlighter.borrow_mut().deref_mut(),
            |highlight| (self.highlighter_format)(highlight, theme),
        );

        let style = theme.style(&self.class, self.last_status.unwrap_or(Status::Active));

        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: style.border,
                ..renderer::Quad::default()
            },
            style.background,
        );

        let text_bounds = bounds.shrink(self.padding);
        // ours: draw long lines scrolled sideways, as cosmic-text keeps the cursor in view.
        let scrolled = Vector::new(horizontal_scroll(&internal.editor, self.wrapping), 0.0);
        // ours: tiny-skia repaints only where the editor's own rectangle changed, and the
        // sideways shift moves that rectangle left of the text area. While scrolled sideways,
        // an invisible quad that changes every frame makes it repaint the whole text area.
        if scrolled.x > 0.0 {
            let flip = !state.repaint_flip.get();
            state.repaint_flip.set(flip);
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        height: text_bounds.height - if flip { 0.5 } else { 0.0 },
                        ..text_bounds
                    },
                    ..renderer::Quad::default()
                },
                iced::Color::TRANSPARENT,
            );
        }

        // ours: paint goes under the glyphs (a layer draws its quads before its text).
        if !self.paint.is_empty() {
            let size = self.text_size.unwrap_or_else(|| renderer.default_size());
            draw_paint(
                renderer,
                internal.editor.buffer(),
                &self.paint,
                text_bounds,
                scrolled.x,
                size.0,
            );
        }

        if internal.editor.is_empty() {
            if let Some(placeholder) = self.placeholder.clone() {
                renderer.fill_text(
                    Text {
                        content: placeholder.into_owned(),
                        bounds: text_bounds.size(),
                        size: self.text_size.unwrap_or_else(|| renderer.default_size()),
                        line_height: self.line_height,
                        font,
                        align_x: text::Alignment::Default,
                        align_y: alignment::Vertical::Top,
                        shaping: text::Shaping::Advanced,
                        wrapping: self.wrapping,
                    },
                    text_bounds.position(),
                    style.placeholder,
                    text_bounds,
                );
            }
        } else {
            renderer.fill_editor(
                &internal.editor,
                text_bounds.position() - scrolled,
                style.value,
                text_bounds,
            );
        }

        // ours: use the laid-out glyphs so wrapping, tabs, wide characters and sideways
        // scrolling all put the marks where the original whitespace is.
        if self.show_whitespace {
            let roles = Roles::of(theme);
            let size = self.text_size.unwrap_or_else(|| renderer.default_size());
            renderer.with_layer(text_bounds, |renderer| {
                for run in internal.editor.buffer().layout_runs() {
                    let trailing = run.text.trim_end_matches([' ', '\t']).len();
                    for glyph in run.glyphs {
                        let x = text_bounds.x + glyph.x - scrolled.x;
                        if x + glyph.w <= text_bounds.x || x >= text_bounds.x + text_bounds.width {
                            continue;
                        }
                        let (mark, colour) = match run.text.as_bytes().get(glyph.start) {
                            Some(b'\t') => ("→", roles.accent_warm),
                            Some(b' ') if glyph.start >= trailing => ("·", roles.accent_warm),
                            Some(b' ') => ("·", roles.fg_subtle),
                            _ => continue,
                        };
                        renderer.fill_text(
                            Text {
                                content: mark.to_string(),
                                bounds: Size::new(glyph.w, run.line_height),
                                size,
                                line_height: self.line_height,
                                font,
                                align_x: text::Alignment::Left,
                                align_y: alignment::Vertical::Top,
                                shaping: text::Shaping::Basic,
                                wrapping: Wrapping::None,
                            },
                            Point::new(x, text_bounds.y + run.line_top),
                            colour,
                            text_bounds,
                        );
                    }
                }
            });
        }

        // ours: each visible line's number, on its first row only (a wrapped line's later rows
        // start part way through it), right-aligned against the text in the left padding. The
        // caret's line (when the caret is drawn) is in `fg`, the rest in `fg_subtle`, and the gap
        // alone sets them apart from the text, as in vim (no divider, and no yellow to vie with
        // headings). tiny-skia clips a text only to its layer, and only when the text's own clip
        // pokes out of it, hence the layer and each number's own box as its clip. It also
        // repaints a right-aligned text's box as if it started where it ends, so each number is
        // placed by its width in the mono font. The box runs on to the text's edge: one just the
        // number's width lost its last digit in the rewrite's right pane.
        if self.line_numbers {
            let size = self.text_size.unwrap_or_else(|| renderer.default_size());
            let gutter = Rectangle {
                x: bounds.x,
                width: text_bounds.x - bounds.x,
                ..text_bounds
            };
            let char_width = size.0 * CHAR_WIDTH_RATIO;
            let right = text_bounds.x - GUTTER_GAP * char_width;
            let caret_line = internal.editor.cursor().position.line;
            let roles = Roles::of(theme);
            renderer.with_layer(gutter, |renderer| {
                for row in internal.editor.buffer().layout_runs() {
                    if row.glyphs.first().is_some_and(|glyph| glyph.start > 0) {
                        continue;
                    }
                    let number = (row.line_i + 1).to_string();
                    let left = right - number.len() as f32 * char_width;
                    let number_box = Rectangle::new(
                        Point::new(left, text_bounds.y + row.line_top),
                        Size::new(text_bounds.x - left, row.line_height),
                    );
                    renderer.fill_text(
                        Text {
                            content: number,
                            bounds: number_box.size(),
                            size,
                            line_height: self.line_height,
                            font,
                            align_x: text::Alignment::Left,
                            align_y: alignment::Vertical::Top,
                            shaping: text::Shaping::Basic,
                            wrapping: Wrapping::None,
                        },
                        number_box.position(),
                        match self.caret && row.line_i == caret_line {
                            true => roles.fg,
                            false => roles.fg_subtle,
                        },
                        number_box,
                    );
                }
            });
        }

        let translation = text_bounds.position() - Point::ORIGIN - scrolled;

        if let Some(focus) = state.focus.as_ref() {
            match selection(&internal.editor) {
                Selection::Caret(position) if self.caret && focus.is_cursor_visible() => {
                    let cursor = Rectangle::new(
                        position + translation,
                        Size::new(
                            1.0,
                            self.line_height
                                .to_absolute(
                                    self.text_size.unwrap_or_else(|| renderer.default_size()),
                                )
                                .into(),
                        ),
                    );

                    if let Some(clipped_cursor) = text_bounds.intersection(&cursor) {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: clipped_cursor,
                                ..renderer::Quad::default()
                            },
                            style.value,
                        );
                    }
                }
                Selection::Range(ranges) => {
                    for range in ranges
                        .into_iter()
                        .filter_map(|range| text_bounds.intersection(&(range + translation)))
                    {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: range,
                                ..renderer::Quad::default()
                            },
                            style.selection,
                        );
                    }
                }
                Selection::Caret(_) => {}
            }
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let is_disabled = self.on_edit.is_none();

        if cursor.is_over(layout.bounds()) {
            if is_disabled {
                mouse::Interaction::NotAllowed
            } else {
                mouse::Interaction::Text
            }
        } else {
            mouse::Interaction::default()
        }
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        let state = tree.state.downcast_mut::<State<Highlighter>>();

        operation.focusable(self.id.as_ref(), layout.bounds(), state);
    }
}

// ours: iced's own editor and theme, as for `Widget`.
impl<'a, Highlighter, Message, Renderer>
    From<TextEditor<'a, Highlighter, Message, iced::Theme, Renderer>>
    for Element<'a, Message, iced::Theme, Renderer>
where
    Highlighter: text::Highlighter,
    Message: 'a,
    Renderer: text::Renderer<Editor = graphics::text::Editor, Font = iced::Font>,
{
    fn from(text_editor: TextEditor<'a, Highlighter, Message, iced::Theme, Renderer>) -> Self {
        Self::new(text_editor)
    }
}

/// ours: how often a drag held past the editor's top or bottom edge scrolls.
const EDGE_SCROLL_TICK: Duration = Duration::from_millis(16);

/// ours: how many lines a drag held `past` pixels beyond the top (negative) or bottom edge scrolls
/// on each tick: slowly right at the edge, faster the further out, and never more than two a
/// tick (about 125 lines a second).
fn edge_scroll_lines(past: f32) -> f32 {
    past.signum() * (past.abs() / 150.0).clamp(0.05, 2.0)
}

enum Update<Message> {
    Click(mouse::Click),
    Drag(Point),
    Release,
    PastePrimary(Point),
    Scroll(mouse::ScrollDelta),
    InputMethod(Ime),
    Binding(Binding<Message>),
}

enum Ime {
    Toggle(bool),
    Preedit {
        content: String,
        selection: Option<ops::Range<usize>>,
    },
    Commit(String),
}

impl<Message> Update<Message> {
    fn from_event<H: Highlighter>(
        event: &Event,
        state: &State<H>,
        bounds: Rectangle,
        padding: Padding,
        cursor: mouse::Cursor,
        key_binding: Option<&dyn Fn(KeyPress) -> Option<Binding<Message>>>,
    ) -> Option<Self> {
        let binding = |binding| Some(Update::Binding(binding));

        match event {
            Event::Mouse(event) => match event {
                mouse::Event::ButtonPressed(mouse::Button::Left) => {
                    if let Some(cursor_position) = cursor.position_in(bounds) {
                        let cursor_position =
                            cursor_position - Vector::new(padding.left, padding.top);

                        let click = mouse::Click::new(
                            cursor_position,
                            mouse::Button::Left,
                            state.last_click,
                        );

                        Some(Update::Click(click))
                    } else if state.focus.is_some() {
                        binding(Binding::Unfocus)
                    } else {
                        None
                    }
                }
                mouse::Event::ButtonReleased(mouse::Button::Left) => Some(Update::Release),
                mouse::Event::ButtonPressed(mouse::Button::Middle) => {
                    let position = cursor.position_in(bounds)?;
                    Some(Update::PastePrimary(
                        position - Vector::new(padding.left, padding.top),
                    ))
                }
                mouse::Event::CursorMoved { .. } => match state.drag_click {
                    Some(_) => {
                        // ours: also when the pointer has left the editor, for edge scrolling.
                        let cursor_position = cursor.position()?
                            - Vector::new(bounds.x + padding.left, bounds.y + padding.top);

                        Some(Update::Drag(cursor_position))
                    }
                    _ => None,
                },
                mouse::Event::WheelScrolled { delta } if cursor.is_over(bounds) => {
                    Some(Update::Scroll(*delta))
                }
                _ => None,
            },
            Event::InputMethod(event) => match event {
                input_method::Event::Opened | input_method::Event::Closed => Some(
                    Update::InputMethod(Ime::Toggle(matches!(event, input_method::Event::Opened))),
                ),
                input_method::Event::Preedit(content, selection) if state.focus.is_some() => {
                    Some(Update::InputMethod(Ime::Preedit {
                        content: content.clone(),
                        selection: selection.clone(),
                    }))
                }
                input_method::Event::Commit(content) if state.focus.is_some() => {
                    Some(Update::InputMethod(Ime::Commit(content.clone())))
                }
                _ => None,
            },
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modified_key,
                physical_key,
                modifiers,
                text,
                ..
            }) => {
                let status = if state.focus.is_some() {
                    Status::Focused {
                        is_hovered: cursor.is_over(bounds),
                    }
                } else {
                    Status::Active
                };

                let key_press = KeyPress {
                    key: key.clone(),
                    modified_key: modified_key.clone(),
                    physical_key: *physical_key,
                    modifiers: *modifiers,
                    text: text.clone(),
                    status,
                };

                if let Some(key_binding) = key_binding {
                    key_binding(key_press)
                } else {
                    Binding::from_key_press(key_press)
                }
                .map(Self::Binding)
            }
            _ => None,
        }
    }
}

// ours: tests of the changes above.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_past_the_edge_scrolls_faster_the_further_out_and_the_right_way() {
        assert!(
            edge_scroll_lines(1.0) > 0.0 && edge_scroll_lines(1.0) < 0.1,
            "slow at the edge"
        );
        assert!(edge_scroll_lines(60.0) > edge_scroll_lines(10.0));
        assert_eq!(
            edge_scroll_lines(-60.0),
            -edge_scroll_lines(60.0),
            "up is down reversed"
        );
        assert_eq!(edge_scroll_lines(5000.0), 2.0, "capped");
    }

    fn caret(line: usize, column: usize) -> Cursor {
        Cursor {
            position: Position { line, column },
            selection: None,
        }
    }

    #[test]
    fn with_text_keeps_a_long_text_whole_with_the_caret_at_the_start() {
        let lines: String = (0..250).map(|i| format!("line {i}\n")).collect();
        for text in [
            String::new(),
            lines.clone(),
            format!("{lines}last"),
            "é\n".repeat(100),
        ] {
            let content: Content = Content::with_text(&text);
            assert_eq!(content.text(), text);
            assert_eq!(content.cursor(), caret(0, 0));
        }
    }

    #[test]
    fn several_edits_colour_again_from_the_first_line_they_changed() {
        let mut content = Content::with_text("a\nb\nc\nd");
        let changed_from = |content: &Content| content.0.borrow().changed_from;
        assert_eq!(changed_from(&content), Some(0), "a new text, from its top");
        // The widget's layout takes it.
        content.0.get_mut().changed_from = None;
        content.perform(Action::Move(Motion::Down));
        assert_eq!(changed_from(&content), None, "moving changes nothing");
        // An indent of lines 1 and 3, top line first: iced would only say line 3.
        for line in [1, 3] {
            content.move_to(caret(line, 0));
            content.perform(Action::Edit(Edit::Insert(' ')));
        }
        assert_eq!(changed_from(&content), Some(1));
        // Backspace at the start of line 1 joins it to line 0.
        content.0.get_mut().changed_from = None;
        content.move_to(caret(1, 0));
        content.perform(Action::Edit(Edit::Backspace));
        assert_eq!(changed_from(&content), Some(0));
    }

    /// Scrolling down at the end of the text opens room past it, up to half the editor, and
    /// scrolling up closes that room before the text moves.
    #[test]
    fn scrolling_at_the_end_of_the_text_goes_on_past_it() {
        // 41 lines in a text area of ten rows, laid out as the widget does: less the room.
        let mut content: Content = Content::with_text(&"line\n".repeat(40));
        let mut scroll = |lines| {
            content.perform(Action::Scroll { lines });
            let internal = content.0.get_mut();
            internal.editor.update(
                Size::new(200.0, 130.0 - internal.past_end),
                iced::Font::default(),
                Pixels(10.0),
                LineHeight::Relative(1.3),
                Wrapping::WordOrGlyph,
                &mut highlighter::PlainText::new(&()),
            );
            let rows_past_end = (internal.past_end / 13.0).round() as usize;
            (content.scroll_line(), rows_past_end)
        };
        assert_eq!(scroll(0), (0, 0), "laid out");
        assert_eq!(scroll(5), (5, 0), "in the text");
        assert_eq!(scroll(1_000), (31, 0), "the last row at the bottom");
        assert_eq!(scroll(3), (34, 3), "three rows of room");
        assert_eq!(scroll(1_000), (36, 5), "the text ends halfway up");
        assert_eq!(scroll(-2), (34, 3), "the room closes with it");
        assert_eq!(scroll(-5), (29, 0), "then the text scrolls");
    }

    /// `text` in an editor of ten rows of 13 pixels and `width` across, laid out as the widget
    /// does, with a closure that lays it out again. It loads the app's font as the app does, or a
    /// letter's width would be up to the fonts each OS has.
    fn laid_out(text: &str, width: f32, wrapping: Wrapping) -> (Content, impl Fn(&mut Content)) {
        graphics::text::font_system()
            .write()
            .expect("no test panics while it loads a font")
            .load_font(crate::ui::theme::FONT_REGULAR.into());
        let lay_out = move |content: &mut Content| {
            let internal = content.0.get_mut();
            internal.editor.update(
                Size::new(width, 130.0 - internal.past_end),
                crate::ui::theme::MONO,
                Pixels(10.0),
                LineHeight::Relative(1.3),
                wrapping,
                &mut highlighter::PlainText::new(&()),
            );
        };
        let mut content = Content::with_text(text);
        lay_out(&mut content);
        (content, lay_out)
    }

    #[test]
    fn scrolling_moves_by_pixels_and_sideways_as_far_as_the_longest_line() {
        let text = format!("{}\n{}", "x".repeat(40), "line\n".repeat(40));
        let (mut content, lay_out) = laid_out(&text, 100.0, Wrapping::None);
        let scroll = |content: &Content| content.0.borrow().editor.buffer().scroll();
        content.scroll_by(Vector::new(0.0, 5.0));
        lay_out(&mut content);
        assert_eq!((scroll(&content).line, scroll(&content).vertical), (0, 5.0));
        content.scroll_by(Vector::new(30.0, 0.0));
        assert_eq!(scroll(&content).horizontal, 30.0);
        content.scroll_by(Vector::new(9_999.0, 0.0));
        let furthest = scroll(&content).horizontal;
        assert!((100.0..200.0).contains(&furthest), "{furthest}");
        content.scroll_by(Vector::new(-9_999.0, 0.0));
        assert_eq!(scroll(&content).horizontal, 0.0);
        // Wrapped, there is nothing to the side.
        let (mut content, _) = laid_out(&text, 100.0, Wrapping::WordOrGlyph);
        content.scroll_by(Vector::new(30.0, 0.0));
        assert_eq!(scroll(&content).horizontal, 0.0);
    }

    #[test]
    fn a_double_click_selects_the_word_it_touches_and_no_other() {
        let word = |at| &"say (the quick) fox"[word_around("say (the quick) fox", at)];
        assert_eq!(word(9), "quick", "at its first letter");
        assert_eq!(word(11), "quick");
        assert_eq!(word(14), "quick", "at its last letter");
        assert_eq!(word(5), "the");
        assert_eq!(&"a   b"[word_around("a   b", 2)], "   ", "spaces");
        assert_eq!(&"it's"[word_around("it's", 1)], "it's");
        assert_eq!(word_around("", 0), 0..0);
    }

    #[test]
    fn a_drag_from_a_double_or_triple_click_selects_whole_words_or_lines() {
        let text = "one two three\nfour five six\nseven";
        let (mut content, _) = laid_out(text, 200.0, Wrapping::None);
        // A row is 13 high and a letter 6 wide.
        let at = |line: f32, column: f32| Point::new(column * 6.0, line * 13.0 + 6.0);
        let mut drag = |click: Action, to: Point| {
            content.perform(Action::Click(at(0.0, 5.0)));
            content.perform(click);
            content.perform(Action::Drag(to));
            content.selection()
        };
        let three = drag(Action::SelectWord, at(0.0, 9.0));
        assert_eq!(three.as_deref(), Some("two three"));
        let back = drag(Action::SelectWord, at(0.0, 1.0));
        assert_eq!(
            back.as_deref(),
            Some("one two"),
            "the word clicked stays in"
        );
        let still = drag(Action::SelectWord, at(0.0, 6.0));
        assert_eq!(still.as_deref(), Some("two"));
        let lines = drag(Action::SelectLine, at(1.0, 2.0));
        assert_eq!(lines.as_deref(), Some("one two three\nfour five six"));
    }

    /// A Markdown text in an editor `rows` rows high and 200 wide, laid out, with the highlighter
    /// the widget would keep for it, and a closure that draws it as the widget's `draw` does.
    fn markdown_editor(
        text: &str,
        rows: f32,
    ) -> (
        Content,
        crate::ui::highlighter::MarkupHighlighter,
        impl Fn(&mut Content, &mut crate::ui::highlighter::MarkupHighlighter),
    ) {
        use crate::core::syntax::Syntax;
        use crate::ui::highlighter::{Colouring, MarkupHighlighter, highlight_format};
        let font = iced::Font::default();
        let colouring = Colouring {
            syntax: Syntax::Markdown,
            markup: false,
            review: Vec::new(),
        };
        let draw = move |content: &mut Content, highlighter: &mut MarkupHighlighter| {
            let internal = content.0.get_mut();
            if let Some(line) = internal.changed_from.take() {
                highlighter.change_line(line);
            }
            let size = Pixels(10.0);
            internal.editor.update(
                Size::new(200.0, rows * size.0 * 1.3),
                font,
                size,
                LineHeight::Relative(1.3),
                Wrapping::WordOrGlyph,
                highlighter,
            );
            internal.editor.highlight(font, highlighter, |highlight| {
                highlight_format(highlight, &iced::Theme::Dark)
            });
        };
        let mut content = Content::with_text(text);
        let mut highlighter = MarkupHighlighter::new(&colouring);
        draw(&mut content, &mut highlighter);
        (content, highlighter, draw)
    }

    /// Whether each line of `content` has any colour or font of its own.
    fn coloured(content: &Content) -> Vec<bool> {
        let internal = content.0.borrow();
        let lines = internal.editor.buffer().lines.iter();
        lines
            .map(|line| !line.attrs_list().spans().is_empty())
            .collect()
    }

    /// A view that starts partway into a wrapped line has rows scrolled off its top. iced counted
    /// the rows in view from that line's first row, so the last lines in view stayed uncoloured.
    #[test]
    fn the_last_line_in_view_is_coloured_when_the_view_starts_inside_a_wrapped_line() {
        // Eight lines of 4 rows, then a heading: the view fits 10 rows, of which the first two
        // belong to a line scrolled off (a row and a half of it).
        let mut text = "word ".repeat(40);
        text = format!("{text}\n").repeat(8);
        text.push_str("# heading");
        let (mut content, mut highlighter, draw) = markdown_editor(&text, 10.0);
        content.perform(Action::Move(Motion::DocumentEnd));
        draw(&mut content, &mut highlighter);
        content.perform(Action::Scroll { lines: 1_000 });
        draw(&mut content, &mut highlighter);
        assert!(
            content.0.borrow().editor.buffer().scroll().vertical > 0.0,
            "the view starts inside a line"
        );
        assert_eq!(coloured(&content).last(), Some(&true), "the heading");
    }

    /// The widget keeps one highlighter while the app puts another document in the editor. It
    /// had read the old text down to the bottom of the view, and iced reports a text of 100
    /// lines or more as changed only from its last hundred, so the top of the new one stayed
    /// plain.
    #[test]
    fn a_new_text_in_the_same_editor_is_coloured_from_its_top() {
        let text = "# heading\n".repeat(250);
        let (_, mut highlighter, draw) = markdown_editor(&text, 10.0);
        assert!(highlighter.current_line() >= 10, "read down the view");
        let mut next = Content::with_text(&text);
        draw(&mut next, &mut highlighter);
        assert!(coloured(&next)[..10].iter().all(|coloured| *coloured));
    }

    /// Lines in view are coloured on every draw, whatever the highlighter was or wasn't told:
    /// here a line changes without a word to it, and still gets its colour, and loses it again.
    #[test]
    fn every_line_in_view_is_coloured_again_on_each_draw() {
        let (mut content, mut highlighter, draw) = markdown_editor("plain\ntext\nhere", 10.0);
        assert_eq!(coloured(&content), [false, false, false]);
        let forget = |content: &mut Content| {
            let internal = content.0.get_mut();
            internal.changed_from = None;
            internal.editor.update(
                Size::new(200.0, 130.0),
                iced::Font::default(),
                Pixels(10.0),
                LineHeight::Relative(1.3),
                Wrapping::WordOrGlyph,
                &mut highlighter::PlainText::new(&()),
            );
        };
        content.move_to(caret(1, 0));
        content.perform(Action::Edit(Edit::Paste(Arc::new("# ".to_string()))));
        forget(&mut content);
        draw(&mut content, &mut highlighter);
        assert_eq!(coloured(&content), [false, true, false]);
        // Enter at the heading's end hands its look to the new line, which must not keep it.
        content.perform(Action::Move(Motion::End));
        content.perform(Action::Edit(Edit::Enter));
        content.perform(Action::Edit(Edit::Insert('x')));
        forget(&mut content);
        draw(&mut content, &mut highlighter);
        assert_eq!(coloured(&content), [false, true, false, false]);
    }

    /// A line above the view still opens a code block for the lines in it, also after an edit up
    /// there that the view never showed.
    #[test]
    fn a_fence_above_the_view_colours_the_lines_in_view_as_code() {
        let mut text = "intro\n".to_string();
        text.push_str(&"line\n".repeat(60));
        let (mut content, mut highlighter, draw) = markdown_editor(&text, 10.0);
        content.perform(Action::Move(Motion::DocumentEnd));
        draw(&mut content, &mut highlighter);
        assert!(coloured(&content).iter().all(|coloured| !coloured));
        // As a suggested edit or a replace does: the caret goes up, the edit is made, and the
        // caret comes back, all before the next draw.
        content.move_to(caret(0, 0));
        content.perform(Action::Edit(Edit::Paste(Arc::new("```\n".to_string()))));
        content.perform(Action::Move(Motion::DocumentEnd));
        draw(&mut content, &mut highlighter);
        let top = content.scroll_line();
        assert!(top > 40, "still at the end");
        assert!(
            coloured(&content)[top..top + 9]
                .iter()
                .all(|coloured| *coloured)
        );
    }

    #[test]
    fn a_line_not_laid_out_yet_counts_its_wrapped_rows() {
        assert_eq!(estimated_rows("", Some(10)), 1);
        assert_eq!(estimated_rows("0123456789", Some(10)), 1);
        assert_eq!(estimated_rows("0123456789a", Some(10)), 2);
        assert_eq!(
            estimated_rows(&"é".repeat(25), Some(10)),
            3,
            "characters, not bytes"
        );
        assert_eq!(
            estimated_rows(&"x".repeat(500), None),
            1,
            "no wrapping, one row"
        );
        assert_eq!(
            estimated_rows("abc", Some(0)),
            3,
            "a width of nothing still ends"
        );
    }

    #[test]
    fn the_gutter_fits_the_widest_line_number_and_a_gap() {
        let chars =
            |line_count| (gutter_width(line_count, 10.0) / (10.0 * CHAR_WIDTH_RATIO)).round();
        assert_eq!(chars(0), 3.0, "empty text is still line 1");
        assert_eq!(chars(9), 3.0);
        assert_eq!(chars(10), 4.0);
        assert_eq!(chars(120), 5.0);
    }

    #[test]
    fn moving_to_a_caret_drops_the_selection() {
        let mut content: Content = Content::with_text("one two");
        content.perform(Action::Select(Motion::End));
        assert_eq!(
            content.cursor().selection,
            Some(Position { line: 0, column: 0 })
        );
        content.move_to(caret(0, 4));
        assert_eq!(content.cursor(), caret(0, 4));
    }
}
