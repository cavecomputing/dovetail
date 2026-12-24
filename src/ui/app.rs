//! The App: its state, the Message enum, `update` (the only place state changes) and `view`.
//! One process shows one document in one window; Settings opens over it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use iced::mouse::ScrollDelta;
use iced::widget::{column, container, responsive, row, space, stack};
use iced::window::{self, Direction};
use iced::{Border, Element, Fill, Size, Subscription, Task, Theme, Vector, event, keyboard};

use crate::core::config::yaml_indent;
use crate::core::counts::Counts;
use crate::core::json::reformat;
use crate::core::lock::Lock;
use crate::core::markdown::fence_language;
use crate::core::opened::{Doc, OpenedDoc, open_doc, open_elsewhere, write_doc};
use crate::core::paths::Paths;
use crate::core::recent::{existing_recent_files, remember_view};
use crate::core::remote::Ssh;
use crate::core::remote_file::{self, CHANGED, Fetched};
use crate::core::rewrite::{Changes, draft_path};
use crate::core::save::{Autosaver, SaveState};
use crate::core::scratch::ScratchView;
use crate::core::settings::{ReadingMode, ScratchSyntax, Settings, Theme as ThemeSetting};
use crate::core::shutdown::{self, Unsaved};
use crate::core::ssh::{complete_keyword, host_block};
use crate::core::syntax::Syntax;
use crate::core::text_file::{DiskStamp, changed_on_disk, read_text};
use crate::core::text_model::{Change, TextModel};
use crate::core::typing::is_code;
use crate::core::untitled;
use crate::core::update::{self, Check};
use crate::ui::assistant_actions::{Assistant, AssistantAction, CardState};
use crate::ui::editor::{Decision, EDITOR_ID, ORIGINAL_ID, Pane};
use crate::ui::file_actions::{HistoryAction, HistoryPanel};
use crate::ui::find_bar::{self, Find, FindAction};
use crate::ui::palette::{self, Palette};
use crate::ui::picker::{self, Picker, PickerAction};
use crate::ui::remote_actions::off_thread;
use crate::ui::settings_panel::{self, Connection, KeyField, Update};
use crate::ui::switcher::{self, Switcher};
use crate::ui::text_editor::{Action, Cursor, Edit, Motion, PaintLook, PaintRun, Position};
use crate::ui::theme::{self, Roles};
#[cfg(all(unix, not(target_os = "macos")))]
use crate::ui::wayland_drop;
use crate::ui::{assistant_view, context_menu, editor, key_guard, status_bar, window_controls};

pub struct App {
    pub paths: Paths,
    pub settings: Settings,
    pub settings_error: Option<String>,
    settings_modified: Option<SystemTime>,
    pub last_comfort_chars: u16,
    system_is_dark: bool,
    /// Whether the window is maximized or fullscreen: no rounded corners then (see
    /// `window_controls::rounded`).
    fills_screen: bool,
    pub theme: Theme,

    main_window: window::Id,

    pub doc: Doc,
    /// Counts the documents this window has shown (`show`), so an answer meant for an earlier
    /// one, such as a save dialog's, is dropped.
    pub document: u64,
    /// The text being edited. While rewriting, the draft.
    pub pane: Pane,
    /// While rewriting (Ctrl+R): the original, read-only on the left of the draft.
    pub original: Option<Pane>,
    /// While rewriting: what the draft changes from the original, lit on both sides.
    pub changes: Changes,
    /// The draft's text as `changes` describes it (see `shift_changes`).
    pub changes_text: String,
    /// Counts the comparisons started, so the answer to an older text is dropped (`Changed`).
    pub diff_generation: u64,
    /// Ctrl+R to act on once the save running now ends (see `toggle_rewrite`).
    pub toggling_rewrite: bool,
    /// While rewriting: why Ctrl+S waits, when the file changed elsewhere since the draft started
    /// from it (`STALE_DRAFT`, then `STALE_DRAFT_AGAIN` once Ctrl+S was refused).
    pub stale_draft: Option<&'static str>,
    /// Whether the file has a paused rewrite waiting for the next Ctrl+R (the pen shows it).
    pub paused_draft: bool,
    /// The Ctrl+P switcher, while it is open.
    pub switcher: Option<Switcher>,
    /// The Ctrl+O picker, while it is open.
    pub picker: Option<Picker>,
    /// The Ctrl+Shift+P palette, while it is open.
    pub palette: Option<Palette>,
    /// Whether the Settings panel is open over the document.
    pub settings_open: bool,
    pub file_history: HistoryPanel,
    /// How many of the screen's pixels make one of ours (2 on a high-resolution screen).
    scale: f32,
    /// What scrolling by whole screen pixels, and zooming by whole sizes, left over.
    scroll_rest: Vector,
    zoom_rest: f32,
    /// The line Ctrl+C or Ctrl+X last took whole, with its line break: pasting it puts it above
    /// the caret's line.
    copied_line: Option<String>,
    /// Whether the view opens at a saved top line, rather than around the cursor.
    scroll_restored: bool,
    /// Why the text must not be edited (open in another window, or it can't be saved); `None`
    /// when it can be.
    pub read_only_reason: Option<String>,
    /// In a JSON, YAML, TOML or INI file, why the text isn't valid (checked after a pause in
    /// typing).
    pub syntax_problem: Option<String>,
    /// Keeps other windows off this document until the process ends.
    pub _doc_lock: Option<Lock>,
    /// The file on disk as this window last read or wrote it.
    pub disk_stamp: Option<DiskStamp>,
    /// A save was refused because the file changed on disk; the status bar offers a way out.
    pub disk_conflict: bool,
    /// A short-lived message for the status bar, such as why a file didn't open, and when
    /// it went up (see `set_notice`).
    pub notice: Option<(String, Instant)>,
    pub autosaver: Autosaver,
    pub saving_since: Option<Instant>,
    pub now: Instant,
    closing: bool,
    /// A document to show in this one's place once the save running now ends (see `leave_for`).
    pub opening: Option<Opening>,
    /// Counts the files asked of a host (`open_remote`), so one that arrives after the window
    /// was pointed somewhere else is dropped.
    pub fetches: u64,
    /// What the status bar says while a file is on its way from a host.
    pub fetching: Option<String>,
    /// When a save to a host that just failed may be tried again (see `HOST_RETRY`).
    host_retry: Option<Instant>,
    /// Closing or leaving a file on a host waited on a save the host didn't take. The text is
    /// kept on this computer, so the next try goes ahead and leaves it there, to be sent when
    /// the file is opened again: a host that is away never holds a window on its file.
    pub leave_unsent: bool,
    /// A Save as to make once the save running now ends (see `save_as`).
    pub saving_as: Option<PathBuf>,

    /// The text's word and token counts. They lag behind typing (see `COUNT_PAUSE`).
    pub counts: Counts,
    /// While rewriting: the original's counts, shown before the draft's.
    pub original_counts: Option<Counts>,
    /// When the latest edit the counts don't include yet was made.
    uncounted_edit: Option<Instant>,
    /// The recent files, for the menu.
    pub recent: Vec<PathBuf>,
    pub menu_open: bool,
    /// The right-click menu, and the place in the window it opened at.
    pub context_menu: Option<iced::Point>,
    /// The Ctrl+F find bar.
    pub find: Find,
    /// The modifier keys held now, for the Replace box's Ctrl+Enter.
    pub modifiers: keyboard::Modifiers,

    /// The assistant pane and its conversation, kept while the window is open.
    pub assistant: Assistant,
    /// The Settings panel's API key field, and how its last connection test went.
    pub key_field: KeyField,
    pub connection: Option<Connection>,
    pub update_status: Update,
}

/// A document waiting to be shown in the window's place.
#[derive(Debug)]
pub enum Opening {
    /// One on this computer, still to be read.
    Doc(Doc),
    /// A file on a host, already fetched.
    Fetched(Fetched),
}

/// What scrolls, for the app to turn into pixels.
#[derive(Debug, Clone, Copy)]
pub enum Scroll {
    /// The wheel or a touchpad over the text or its scroll bar.
    Wheel(ScrollDelta),
    /// The scroll bar, by rows.
    Rows(f32),
}

#[derive(Debug, Clone)]
pub enum Message {
    Edit(Action),
    Indent,
    Unindent,
    /// Enter in the editor: a new line, indented like the caret's (`Pane::new_line`). In a
    /// Markdown file Enter without Shift also continues a list (`Pane::markdown_new_line`).
    NewLine {
        shift: bool,
    },
    /// Backspace in the editor, which takes back a whole indent in a line's leading spaces
    /// (`Pane::backspace`).
    Backspace,
    /// Ctrl+Backspace, Ctrl+Delete and their macOS keys: delete from the caret to where the
    /// motion goes, such as the start of the word (`Pane::delete_to`).
    DeleteTo(Motion),
    /// Alt+↑ or Alt+↓ in the editor: move the caret's line, or the selected lines, up (`up`) or
    /// down one line (`Pane::move_lines`).
    MoveLines {
        up: bool,
    },
    /// Ctrl+Shift+D in the editor: copy the caret's line, or the selected lines, to just below
    /// (`Pane::duplicate_lines`).
    DuplicateLines,
    /// Ctrl+Shift+K in the editor: delete the caret's line, or the selected lines
    /// (`Pane::delete_lines`).
    DeleteLines,
    /// Ctrl+D in the editor: select the word at the caret, or the next place the selected text
    /// appears as well (`Pane::select_next_match`).
    SelectNextMatch,
    /// Ctrl+B or Ctrl+I in the editor: in a Markdown file, put this marker (bold's `**` or
    /// italic's `_`, a `*` inside a word) around the selection, or take it off
    /// (`Pane::toggle_marker`).
    ToggleMarker(&'static str),
    /// Ctrl+/ in the editor: in a script or config file, comment out the lines or uncomment them
    /// (`Pane::toggle_comment`).
    ToggleComment,
    /// Ctrl+Shift+Enter in the editor: in a Markdown file, tick the lines' task boxes, untick them,
    /// or give the lines boxes (`Pane::toggle_tasks`).
    ToggleTasks,
    Undo,
    Redo,
    /// A right click in the editor, at this place in the window: opens the context menu there.
    ContextMenu(iced::Point),
    /// A context menu row's message: runs it, closes the menu and returns to the text.
    Context(Box<Message>),
    /// The context menu's Paste: the clipboard's text goes in at the caret.
    Paste,
    /// Ctrl+R and the pen button: start a rewrite, or pause the one under way.
    ToggleRewrite,
    /// Ctrl+Shift+R: the rewrite's draft back to the file as last saved.
    ResetRewrite,
    /// Selecting and the like in the original, read-only beside a rewrite's draft.
    Original(Action),
    /// The wheel, a touchpad or the scroll bar, over the text or over a rewrite's original.
    Scroll(Scroll),
    OriginalScroll(Scroll),
    /// Ctrl+C in a rewrite's original.
    OriginalClip,
    /// How many of the screen's pixels make one of ours, when the window opens or that changes.
    Rescaled(f32),
    /// What the draft changes from the original, compared off the UI thread; the number says
    /// which comparison it answers.
    Changed(u64, Changes),
    /// Ctrl+X or Ctrl+C: copy the selected text, or the caret's line with nothing selected, and
    /// delete it for Ctrl+X (`cut`).
    Clip {
        cut: bool,
    },
    /// Accept or reject suggested edits (their buttons in the text, Tab or Esc).
    Decide(Decision),
    Tick(Instant),
    /// A save of the document with this number (`App::document`) ended: its generation and
    /// how it went.
    Saved(u64, u64, Result<Option<DiskStamp>, String>),
    /// The counts of the document with this number (`App::document`).
    Counted(u64, Counts),
    /// A rewrite's original counted, for the document the number names.
    OriginalCounted(u64, Counts),
    /// The syntax check of the document with this number (`App::document`) ended.
    SyntaxChecked(u64, Option<String>),
    /// Format (`minify` off) or Minify a .json file's text.
    ReformatJson {
        minify: bool,
    },
    /// Put a `Host` block of the usual options into an SSH config file, after the caret's line.
    InsertHostBlock,

    WindowOpened,
    CursorToMiddle(Size),
    CloseRequested,
    WindowClosed,
    Drag,
    Resize(Direction),
    Minimize,
    ToggleMaximize,
    /// The window changed size: on GNOME, ask whether it fills the screen now (square corners then).
    WindowResized,
    FillsScreen(bool),

    ToggleMenu,
    CloseMenu,
    /// Enter outside the editor: steps through the find bar's matches (back with Shift).
    EnterKey {
        shift: bool,
    },
    NewFile,
    OpenDialog,
    Save,
    SaveAs,
    /// The Save as dialog's answer, for the document with this number (`App::document`).
    SaveAsPicked(u64, PathBuf),
    /// The Save selection dialog's answer, for the document with this number: the file, then
    /// where the selected text started in scratch (a byte offset) and the text itself.
    SelectionPicked(u64, PathBuf, usize, String),
    OpenPath(PathBuf),
    /// A file asked of its host (the request with this number, `App::fetches`) arrived, or why
    /// it didn't.
    Fetched(u64, Result<Fetched, String>),
    /// Reload's answer for a file on a host, for the document with this number.
    Reloaded(u64, Result<Fetched, String>),
    OpenSettings,
    FileHistory(HistoryAction),
    CheckUpdate,
    CheckedUpdate(Result<Check, String>),
    InstallUpdate,
    InstalledUpdate(Result<(), String>),
    OpenScratch,
    OpenSwitcher,
    SwitcherQuery(String),
    /// ↑ or ↓: moves the highlight in the picker, the switcher or the palette, whichever is open.
    SwitcherMove(i32),
    SwitcherOpen,
    /// Open the switcher's row with this number: Ctrl+1 to Ctrl+9 (Ctrl+0 is `OpenScratch`, its
    /// row 0), or a click.
    SwitcherPick(usize),
    OpenPalette,
    PaletteQuery(String),
    /// Run the palette's tool with this number (Enter runs the highlighted one).
    PaletteRun(usize),

    ReloadFromDisk,
    KeepMine,
    /// The window has the keyboard again: a file changed on disk meanwhile is read again, when
    /// nothing in this window is unsaved (2026-11-13; before, only the next save noticed).
    WindowFocused,

    /// The settings as the Settings panel (or a shortcut) just changed them.
    Setting(Settings),
    /// Ctrl+= and Ctrl+-: the font a size bigger or smaller.
    Zoom(f32),
    /// Ctrl+Shift+L and the menu: line numbers on or off.
    ToggleLineNumbers,
    /// Ctrl+Shift+E and the menu: word wrap on or off.
    ToggleWordWrap,
    /// Once a second: rereads settings.toml if it changed, and takes down an old notice.
    PollSettings,
    SystemTheme(iced::theme::Mode),

    Assistant(AssistantAction),
    Picker(PickerAction),
    /// The wheel or a touchpad over the Ctrl+O list.
    PickerWheel(ScrollDelta),
    Find(FindAction),
    /// The modifier keys held changed.
    Modifiers(keyboard::Modifiers),
    /// Tab outside the editor, such as in the find bar: the keyboard to the next text box, or
    /// the one before (`back`, with Shift).
    FocusNext {
        back: bool,
    },
}

/// Runs the app on `doc` until its window closes, with the Ctrl+O picker open on `folder` if
/// it was launched on one.
pub fn run(doc: Doc, folder: Option<PathBuf>) -> iced::Result {
    let new = move || App::with_paths_in(doc.clone(), folder.clone(), Paths::detect());
    iced::daemon(new, App::update, App::view)
        .title(App::title)
        .theme(App::theme)
        .style(App::style)
        .subscription(App::subscription)
        .font(theme::FONT_REGULAR)
        .font(theme::FONT_BOLD)
        .font(theme::FONT_ITALIC)
        .default_font(theme::MONO)
        .run()
}

// macOS sets all three of its fields below, which clippy would call a needless `..Default`.
#[cfg_attr(target_os = "macos", allow(clippy::needless_update))]
fn window_settings() -> window::Settings {
    window::Settings {
        // Fits a 1080p laptop screen at Windows' usual 150% scale: 720 high, less the taskbar.
        size: Size::new(960.0, 640.0),
        min_size: Some(Size::new(360.0, 240.0)),
        // macOS keeps its own title bar, see-through and untitled: its buttons sit in our top
        // strip, and it resizes the window itself (see `window_controls`).
        decorations: cfg!(target_os = "macos"),
        exit_on_close_request: false,
        // GNOME: the corners are ours to round, so what's outside them must show through.
        transparent: window_controls::rounded(),
        // X11 and Windows show this on the taskbar (Windows also in Alt+Tab, scaled up from its
        // small icon). Wayland finds the icon through the .desktop file, and macOS, which has no
        // window icons, through the app bundle.
        icon: window::icon::from_rgba(APP_ICON_RGBA.to_vec(), 64, 64).ok(),
        platform_specific: window::settings::PlatformSpecific {
            // Each OS has its own fields here, and only Linux has an app id.
            #[cfg(target_os = "linux")]
            application_id: crate::brand::APP_ID.to_string(),
            #[cfg(target_os = "macos")]
            title_hidden: true,
            #[cfg(target_os = "macos")]
            titlebar_transparent: true,
            #[cfg(target_os = "macos")]
            fullsize_content_view: true,
            // Windows draws no edge round an undecorated window unless asked: a drop shadow
            // (iced warns of a 1px line along the top), and rounded corners on Windows 11.
            #[cfg(target_os = "windows")]
            undecorated_shadow: true,
            #[cfg(target_os = "windows")]
            corner_preference: window::settings::platform::CornerPreference::Round,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// How long typing must pause before the counts are redone. Counting a long text takes a while
/// (about 2 ms for 1 MB), too long to do on every key.
const COUNT_PAUSE: Duration = Duration::from_millis(300);

/// How many rows a notch of the mouse wheel scrolls.
const NOTCH_ROWS: f32 = 4.0;

/// How strongly a rewrite's changes are lit, on top of a suggestion's tint: a little less than a
/// suggestion, so they don't pull the eye from the text.
const CHANGE_ALPHA: f32 = 0.75;

/// How long a save to a host that failed waits before it is tried again by itself. A file here
/// is tried again after each autosave delay; a host that is away would be asked several times a
/// second. Ctrl+S and closing the window try at once.
const HOST_RETRY: Duration = Duration::from_secs(5);

/// How long a notice stays in the status bar: long enough to read, gone before it goes stale.
const NOTICE_TIME: Duration = Duration::from_secs(6);

/// The app icon at 64x64, as raw RGBA bytes (made from assets/icon/icon.svg, see its README).
const APP_ICON_RGBA: &[u8] = include_bytes!("../../assets/icon/icon-64.rgba");

impl App {
    /// The app on `doc`, with the Ctrl+O picker open on `folder` if there is one.
    pub fn with_paths_in(doc: Doc, folder: Option<PathBuf>, paths: Paths) -> (App, Task<Message>) {
        let (mut app, tasks) = App::with_paths(doc, paths);
        let picker = folder.map_or_else(Task::none, |folder| app.open_picker_in(&folder));
        (app, Task::batch([tasks, picker]))
    }

    /// The app on `doc`, with its config and data folders given (tests give their own).
    pub fn with_paths(doc: Doc, paths: Paths) -> (App, Task<Message>) {
        let (settings, settings_error) = Settings::load(&paths.settings_file());
        // A file on a host has to be fetched: the window starts on scratch and asks for it.
        let (doc, remote) = match doc {
            Doc::Remote { remote, .. } => (Doc::Scratch, Some(remote)),
            doc => (doc, None),
        };
        let opened = open_doc(doc, &paths);
        let pane = pane_for(&opened);

        let (main_window, open) = window::open(window_settings());

        let mut app = App {
            settings_modified: modified_time(&paths),
            recent: existing_recent_files(&paths.data_dir),
            counts: Counts::of(&opened.text),
            original_counts: None,
            uncounted_edit: None,
            last_comfort_chars: match settings.reading_mode {
                ReadingMode::Comfort { chars } => chars,
                ReadingMode::FullWidth => 80,
            },
            autosaver: Autosaver::new(Duration::from_millis(settings.autosave_delay_ms)),
            theme: theme::gruvbox(settings.theme != ThemeSetting::Light),
            system_is_dark: true,
            fills_screen: false,
            paths,
            settings,
            settings_error,
            main_window,
            doc: opened.doc,
            document: 0,
            pane,
            original: None,
            changes: Changes::default(),
            changes_text: String::new(),
            diff_generation: 0,
            toggling_rewrite: false,
            stale_draft: None,
            paused_draft: false,
            switcher: None,
            picker: None,
            palette: None,
            settings_open: false,
            file_history: HistoryPanel::Closed,
            scale: 1.0,
            scroll_rest: Vector::ZERO,
            zoom_rest: 0.0,
            copied_line: None,
            scroll_restored: opened.scroll_line.is_some(),
            read_only_reason: opened.read_only_reason,
            syntax_problem: None,
            _doc_lock: opened.lock,
            disk_stamp: opened.disk_stamp,
            disk_conflict: false,
            notice: None,
            saving_since: None,
            now: Instant::now(),
            closing: false,
            opening: None,
            fetches: 0,
            fetching: None,
            host_retry: None,
            leave_unsent: false,
            saving_as: None,
            menu_open: false,
            context_menu: None,
            find: Find::default(),
            modifiers: keyboard::Modifiers::default(),
            assistant: Assistant::default(),
            key_field: KeyField::default(),
            connection: None,
            update_status: Update::Idle,
        };
        app.set_notice(opened.notice);
        // Only opening the file sends text that never reached its host, so say it waits.
        let data_dir = &app.paths.data_dir;
        if let Some(unsent) = (remote_file::unsent(data_dir).into_iter())
            .find(|remote| !open_elsewhere(data_dir, &remote.as_path()))
        {
            let words = format!("Edits to {unsent} never reached it: open it to send them");
            app.set_notice(Some(words));
        }
        let resumed = app.resume_rewrite();
        let fetch = remote.map_or_else(Task::none, |remote| app.open_remote(remote));
        let tasks = Task::batch([
            resumed,
            fetch,
            app.check_syntax(),
            open.map(|_| Message::WindowOpened),
            iced::system::theme().map(Message::SystemTheme),
        ]);
        (app, tasks)
    }

    /// Makes `opened` this window's document in place of the one it showed, as if the window had
    /// been launched on it: its text, cursor, lock (the old one's goes), and a fresh undo history
    /// and save state. The find bar closes, and the assistant starts a new chat (its pane stays as
    /// it was), since both were about the old text.
    pub fn show(&mut self, opened: OpenedDoc) -> Task<Message> {
        self.remember_place();
        self.forget_host_file();
        self.document += 1;
        self.file_history = HistoryPanel::Closed;
        self.pane = pane_for(&opened);
        self.counts = Counts::of(&opened.text);
        self.uncounted_edit = None;
        self.doc = opened.doc;
        self.read_only_reason = opened.read_only_reason;
        self._doc_lock = opened.lock;
        self.disk_stamp = opened.disk_stamp;
        self.disk_conflict = false;
        self.autosaver = Autosaver::new(Duration::from_millis(self.settings.autosave_delay_ms));
        self.saving_since = None;
        self.host_retry = None;
        self.leave_unsent = false;
        // Text that never reached its host is saved as soon as it shows.
        if opened.unsent {
            let now = Instant::now();
            self.autosaver.edited(now);
            self.saving_since = Some(now);
        }
        if opened.notice.is_some() {
            self.set_notice(opened.notice);
        }
        self.recent = existing_recent_files(&self.paths.data_dir);
        self.find = Find::default();
        self.assistant.new_chat();
        self.syntax_problem = None;
        self.toggling_rewrite = false;
        let resumed = self.resume_rewrite();
        let focus = iced::widget::operation::focus(editor::EDITOR_ID);
        Task::batch([resumed, self.count(), self.check_syntax(), focus])
    }

    fn title(&self, _window: window::Id) -> String {
        match self.untitled_number() {
            Some(number) => format!("Untitled {number}"),
            None => status_bar::title(&self.doc),
        }
    }

    /// The N of "Untitled N" when this window is one opened with Ctrl+N (`core/untitled.rs`).
    pub fn untitled_number(&self) -> Option<u32> {
        untitled::number(&self.paths.data_dir, self.doc.path()?)
    }

    fn theme(&self, _window: window::Id) -> Theme {
        self.theme.clone()
    }

    /// The default style, except the window behind the page is see-through where we round it.
    fn style(&self, theme: &Theme) -> iced::theme::Style {
        let mut style = iced::theme::Base::base(theme);
        if window_controls::rounded() {
            style.background_color = iced::Color::TRANSPARENT;
        }
        style
    }

    /// The window's corner radius: ours on GNOME, none anywhere else or while maximized.
    pub fn corner(&self) -> f32 {
        match window_controls::rounded() && !self.fills_screen {
            true => window_controls::CORNER,
            false => 0.0,
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // Ctrl+wheel (⌘ on macOS) zooms the text instead of scrolling it, like Ctrl+= and
            // Ctrl+-, a size for each notch.
            Message::Scroll(Scroll::Wheel(delta))
            | Message::OriginalScroll(Scroll::Wheel(delta))
                if self.modifiers.command() =>
            {
                let sizes = self.zoom_rest + self.wheel_notches(delta).y;
                self.zoom_rest = sizes.fract();
                if sizes.trunc() != 0.0 {
                    return self.update(Message::Zoom(sizes.trunc()));
                }
            }
            Message::PickerWheel(delta) => {
                let rows = -self.wheel_notches(delta).y * NOTCH_ROWS;
                return self.update_picker(PickerAction::Scroll(rows));
            }
            Message::Scroll(scroll) => {
                let by = self.scroll_pixels(scroll);
                self.pane.content.scroll_by(by);
            }
            Message::OriginalScroll(scroll) => {
                let by = self.scroll_pixels(scroll);
                if let Some(original) = &mut self.original {
                    original.content.scroll_by(by);
                }
            }
            Message::Rescaled(scale) => self.scale = scale,
            // Shift+click selects from where the selection began (or the caret) to the click, as
            // a drag that ended there would. A plain click would drop the selection.
            Message::Edit(Action::Click(at)) if self.modifiers.shift() => {
                return self.update(Message::Edit(Action::Drag(at)));
            }
            Message::Original(Action::Click(at)) if self.modifiers.shift() => {
                return self.update(Message::Original(Action::Drag(at)));
            }
            // A read-only window still scrolls, selects and copies, but never changes the text.
            Message::Edit(action) if action.is_edit() && !self.editable() => {}
            // In code, brackets and quotes close themselves.
            Message::Edit(Action::Edit(Edit::Insert(typed))) if is_code(self.typing_syntax()) => {
                let edited = self.pane.type_in_code(typed, self.typing_syntax());
                self.after_edit(edited);
            }
            // A line copied whole goes in above the caret's line, not into the middle of it.
            Message::Edit(Action::Edit(Edit::Paste(text)))
                if self.copied_line.as_ref() == Some(&*text) && self.pane.one_caret() =>
            {
                let edited = self.pane.paste_line(&text);
                self.after_edit(edited);
            }
            Message::Edit(action) => {
                let edited = self.pane.perform(action);
                self.after_edit(edited);
            }
            // With nothing selected, the caret's line. An empty one is cut without replacing what
            // is on the clipboard. The text comes from the model, as the widget's has the
            // suggestions in it.
            Message::Clip { cut } => {
                let selected = self.pane.copied();
                self.copied_line = match selected {
                    None if !self.pane.caret_line().is_empty() => {
                        Some(format!("{}\n", self.pane.caret_line()))
                    }
                    _ => None,
                };
                let delete = match (cut, &selected) {
                    (true, Some(_)) => self.update(Message::Edit(Action::Edit(Edit::Delete))),
                    (true, None) => self.update(Message::DeleteLines),
                    (false, _) => Task::none(),
                };
                let copied = selected.or(self.copied_line.clone());
                let write = copied.map_or(Task::none(), iced::clipboard::write);
                return Task::batch([delete, write]);
            }
            Message::OriginalClip => {
                if let Some(text) = self.original.as_ref().and_then(Pane::copied) {
                    return iced::clipboard::write(text);
                }
            }
            // The editing keys `editor::key_binding` binds. A read-only window takes none of them.
            Message::Indent
            | Message::Unindent
            | Message::NewLine { .. }
            | Message::Backspace
            | Message::DeleteTo(_)
            | Message::MoveLines { .. }
            | Message::DuplicateLines
            | Message::DeleteLines
            | Message::SelectNextMatch
            | Message::ToggleMarker(_)
            | Message::ToggleComment
            | Message::ToggleTasks => {
                if !self.editable() {
                    return Task::none();
                }
                // Ctrl+D's other places take Backspace and Enter; any other key lets them go.
                if !matches!(
                    message,
                    Message::Backspace | Message::NewLine { .. } | Message::SelectNextMatch
                ) {
                    self.pane.clear_others();
                }
                let syntax = self.syntax();
                // In a Markdown code block, the block's language decides how typing behaves.
                let typing = self.typing_syntax();
                // A YAML file nests by its own step, 2 when it has none yet (and in a Markdown
                // code block).
                let tab_spaces = match typing {
                    Syntax::Yaml if syntax == Syntax::Yaml => yaml_indent(self.pane.model.text()),
                    Syntax::Yaml => 2,
                    _ => usize::from(self.settings.tab_spaces),
                };
                let markdown = syntax == Syntax::Markdown;
                // Tab at the end of a keyword's start in an SSH config finishes the keyword.
                let completion = match syntax {
                    Syntax::SshConfig if self.pane.selection().is_none() => {
                        complete_keyword(self.pane.model.text(), self.pane.caret())
                    }
                    _ => None,
                };
                let edited = match message {
                    Message::Indent => match completion {
                        Some((typed, keyword)) => self.pane.replace_all(&[typed], &keyword),
                        None => self.pane.indent(tab_spaces, markdown),
                    },
                    Message::Unindent => self.pane.unindent(tab_spaces, markdown),
                    Message::NewLine { shift: false }
                        if is_code(typing) || typing == Syntax::Yaml =>
                    {
                        self.pane.code_new_line(tab_spaces, typing)
                    }
                    Message::NewLine { shift: false } if markdown => {
                        self.pane.markdown_new_line(tab_spaces)
                    }
                    Message::NewLine { .. } => self.pane.new_line(),
                    Message::Backspace => self.pane.backspace(tab_spaces, typing),
                    Message::DeleteTo(motion) => self.pane.delete_to(motion),
                    Message::MoveLines { up } => self.pane.move_lines(up),
                    Message::DuplicateLines => self.pane.duplicate_lines(),
                    Message::DeleteLines => self.pane.delete_lines(),
                    Message::SelectNextMatch => self.pane.select_next_match(),
                    Message::ToggleMarker(marker) if markdown => self.pane.toggle_marker(marker),
                    Message::ToggleTasks if markdown => self.pane.toggle_tasks(),
                    Message::ToggleComment => match syntax.comment_marker() {
                        Some(marker) => self.pane.toggle_comment(marker),
                        None => Ok(false),
                    },
                    // Ctrl+B, Ctrl+I and Ctrl+Shift+Enter outside Markdown do nothing, and the arm's
                    // pattern lets no other message in.
                    _ => Ok(false),
                };
                self.after_edit(edited);
            }
            Message::Undo | Message::Redo => {
                // Also the menu's undo and redo, which close it.
                self.menu_open = false;
                if !self.editable() {
                    return Task::none();
                }
                let changed = match message {
                    Message::Undo => self.pane.undo(),
                    _ => self.pane.redo(),
                };
                if changed {
                    self.text_changed();
                }
            }
            Message::Decide(decision) => self.decide(decision),
            Message::ToggleRewrite => return self.toggle_rewrite(),
            Message::ResetRewrite => self.reset_rewrite(),
            Message::Original(action) => {
                if let Some(original) = &mut self.original
                    && !action.is_edit()
                {
                    let _ = original.perform(action);
                }
            }
            Message::Changed(generation, found) if generation == self.diff_generation => {
                self.changes = found;
            }
            // Of a text since edited; the next comparison is on its way.
            Message::Changed(..) => {}
            Message::Tick(now) => {
                self.now = now;
                let mut tasks = Vec::new();
                if self
                    .uncounted_edit
                    .is_some_and(|edited| now.duration_since(edited) >= COUNT_PAUSE)
                {
                    self.uncounted_edit = None;
                    tasks.push(self.count());
                    tasks.push(self.check_syntax());
                    tasks.push(self.find_changes());
                }
                // Over a file changed on disk, saves wait for Reload or Keep mine; after a host
                // didn't take one, for `HOST_RETRY`.
                let retry = self.host_retry.is_none_or(|at| now >= at);
                if !self.disk_conflict && retry && self.autosaver.should_save_now(now) {
                    tasks.push(self.save(now));
                }
                return Task::batch(tasks);
            }
            // A save of a document the window has left; its own saver went with it.
            Message::Saved(document, ..) if document != self.document => {}
            Message::Saved(_, generation, result) => {
                let failed = result.is_err();
                let remote = matches!(self.doc, Doc::Remote { .. });
                let changed_on_host = result.as_ref().err().map(String::as_str) == Some(CHANGED);
                self.host_retry = (failed && remote).then(|| Instant::now() + HOST_RETRY);
                let leaving = self.closing || self.opening.is_some();
                // Said once, it holds while the host keeps failing: the retries don't unsay it.
                let away = failed && remote && !changed_on_host;
                self.leave_unsent = away && (leaving || self.leave_unsent);
                if away && leaving {
                    let again = if self.closing { "close" } else { "open" };
                    let words = format!("Kept on this computer: {again} again to send it later");
                    self.set_notice(Some(words));
                }
                // A rewrite's draft has a file of its own, not the document's.
                let rewriting = self.original.is_some();
                if let Ok(Some(stamp)) = result
                    && !rewriting
                {
                    self.disk_stamp = Some(stamp);
                }
                self.autosaver.finish(generation, result.map(|_| ()));
                if self.autosaver.state() == SaveState::Saved {
                    self.saving_since = None;
                    shutdown::forget();
                } else {
                    // Still unsaved, but as of the file this save wrote.
                    self.remember_unsaved();
                }
                self.disk_conflict = match &self.doc {
                    Doc::File { path, .. } if failed && !rewriting => {
                        changed_on_disk(path, self.disk_stamp)
                    }
                    Doc::Remote { .. } => changed_on_host,
                    _ => false,
                };
                if self.closing && failed {
                    // Stay open; the status bar shows why the save failed.
                    self.closing = false;
                } else if self.closing {
                    return self.continue_closing();
                } else if let Some(next) = self.opening.take() {
                    self.saving_as = None;
                    // A file here is saved once more as the window leaves it. One on a host
                    // would be sent and waited for again, without end while its host is away.
                    if !(failed && remote) {
                        return self.leave_for(next);
                    }
                } else if let Some(path) = self.saving_as.take() {
                    return self.save_as(path);
                } else if std::mem::take(&mut self.toggling_rewrite) {
                    return self.toggle_rewrite();
                }
            }
            Message::Counted(document, counts) if document == self.document => self.counts = counts,
            Message::Counted(..) => {}
            Message::OriginalCounted(document, counts) if document == self.document => {
                self.original_counts = Some(counts);
            }
            Message::OriginalCounted(..) => {}
            Message::SyntaxChecked(document, problem) if document == self.document => {
                self.syntax_problem = problem;
            }
            Message::SyntaxChecked(..) => {}
            Message::ReformatJson { minify } => {
                self.menu_open = false;
                if !self.editable() {
                    return Task::none();
                }
                let indent = (!minify).then_some(usize::from(self.settings.tab_spaces));
                let text = self.pane.model.text();
                match reformat(text, indent) {
                    // Already laid out that way: no undo step for nothing.
                    Ok(reformatted) if reformatted == text => {}
                    // One undo step, so Ctrl+Z brings the old layout back.
                    Ok(reformatted) => {
                        let whole = 0..text.len();
                        let edited = self.pane.replace_all(&[whole], &reformatted);
                        self.after_edit(edited);
                    }
                    // The problem goes where the JSON check puts it, so it isn't said twice.
                    Err(problem) => {
                        self.syntax_problem = Some(problem);
                        let action = if minify { "minify" } else { "format" };
                        self.set_notice(Some(format!("Can't {action} invalid JSON")));
                    }
                }
                return iced::widget::operation::focus(editor::EDITOR_ID);
            }
            Message::InsertHostBlock => {
                if !self.editable() {
                    return Task::none();
                }
                // The OS user name is the likeliest `User`; "user" when the OS doesn't say.
                let user = std::env::var("USER")
                    .or_else(|_| std::env::var("USERNAME"))
                    .unwrap_or_else(|_| "user".to_string());
                let indent = usize::from(self.settings.tab_spaces);
                let (at, block, alias) =
                    host_block(self.pane.model.text(), self.pane.caret(), indent, &user);
                let here = at..at;
                let edited = self.pane.replace_all(&[here], &block);
                if edited == Ok(true) {
                    // The placeholder name is selected, so typing names the host.
                    self.pane.select(alias);
                }
                self.after_edit(edited);
                return iced::widget::operation::focus(editor::EDITOR_ID);
            }

            Message::WindowOpened => {
                #[cfg(target_os = "macos")]
                window_controls::quit_closes_window();
                // Launched on a folder, the picker is open over the text and has the keyboard.
                let focus = match self.picker {
                    Some(_) => Task::batch([
                        iced::widget::operation::focus(picker::PICKER_ID),
                        iced::widget::operation::move_cursor_to_end(picker::PICKER_ID),
                    ]),
                    None => iced::widget::operation::focus(editor::EDITOR_ID),
                };
                let scale = window::scale_factor(self.main_window).map(Message::Rescaled);
                let focus = Task::batch([focus, scale]);
                // Under Wayland, files dropped on the window come through the clipboard crate.
                // Elsewhere winit hears them (`shortcut`).
                #[cfg(all(unix, not(target_os = "macos")))]
                let focus = Task::batch([focus, wayland_drop::listen()]);
                if self.scroll_restored {
                    return focus;
                }
                let size = window::size(self.main_window).map(Message::CursorToMiddle);
                return Task::batch([focus, size]);
            }
            Message::CursorToMiddle(size) => return self.scroll_cursor_to_middle(size),
            // Don't interrupt the replacement between moving the old app and installing the new one.
            Message::CloseRequested if matches!(self.update_status, Update::Installing(_)) => {
                self.set_notice(Some(
                    "Update in progress. Wait for it to finish before closing".into(),
                ));
            }
            Message::CloseRequested => {
                // The host didn't take the save the last close waited on: the text stays on
                // this computer, and the window goes.
                if self.leave_unsent && !self.autosaver.is_saving() && !self.save_before_leaving() {
                    return Task::none();
                }
                self.closing = true;
                // Closing replaces a pending open or Save as; a close that fails doesn't bring
                // them back.
                self.opening = None;
                self.call_off_fetch();
                self.saving_as = None;
                self.toggling_rewrite = false;
                // A reply on its way is cancelled; it never holds the window open.
                self.assistant.stop();
                if matches!(self.doc, Doc::Scratch) && self.editable() {
                    let _ = self.scratch_view().save(&self.paths.data_dir);
                }
                self.remember_place();
                return self.continue_closing();
            }
            Message::WindowClosed => {
                // An untitled window nobody typed in leaves nothing behind.
                if self.untitled_number().is_some()
                    && self.pane.model.text().is_empty()
                    && let Some(draft) = self.doc.path()
                {
                    untitled::remove_if_empty(draft);
                }
                return iced::exit();
            }
            Message::Drag => return window::drag(self.main_window),
            Message::Resize(direction) => return window::drag_resize(self.main_window, direction),
            Message::Minimize => return window::minimize(self.main_window, true),
            Message::ToggleMaximize => return window::toggle_maximize(self.main_window),
            Message::WindowResized => {
                let id = self.main_window;
                return window::is_maximized(id)
                    .then(move |maximized| {
                        window::mode(id)
                            .map(move |mode| maximized || mode == window::Mode::Fullscreen)
                    })
                    .map(Message::FillsScreen);
            }
            Message::FillsScreen(fills_screen) => self.fills_screen = fills_screen,

            Message::ToggleMenu => {
                let open = !self.menu_open;
                self.close_panels();
                self.menu_open = open;
                self.recent = existing_recent_files(&self.paths.data_dir);
            }
            Message::ContextMenu(at) => {
                self.close_panels();
                self.context_menu = Some(at);
            }
            Message::Context(message) => {
                self.context_menu = None;
                let focus = iced::widget::operation::focus(editor::EDITOR_ID);
                return Task::batch([self.update(*message), focus]);
            }
            Message::Paste => {
                return iced::clipboard::read().and_then(|text| {
                    Task::done(Message::Edit(Action::Edit(Edit::Paste(Arc::new(text)))))
                });
            }
            // Esc, or a click outside: closes the menu, the picker, the switcher, the palette and
            // Settings. With none of them open, Esc closes the find bar.
            Message::CloseMenu => {
                self.file_history = HistoryPanel::Closed;
                let closed = self.close_panels() | std::mem::take(&mut self.settings_open);
                // The find bar sits under all of those, so it closes on an Esc of its own, after
                // the go to line box over it. Then Esc lets go of Ctrl+D's other places.
                if !closed
                    && self.find.line.take().is_none()
                    && !std::mem::take(&mut self.find.open)
                {
                    self.pane.clear_others();
                }
                return iced::widget::operation::focus(editor::EDITOR_ID);
            }
            Message::EnterKey { shift } => {
                if self.find.open {
                    let step = if shift { -1 } else { 1 };
                    return self.update_find(FindAction::Step(step));
                }
            }
            Message::NewFile => return self.new_window(),
            // A dialog answered after the window moved on would act on the wrong document.
            Message::SaveAsPicked(document, _) | Message::SelectionPicked(document, ..)
                if document != self.document =>
            {
                let words = "That dialog was for the document this window showed before";
                self.set_notice(Some(words.to_string()));
            }
            Message::Save => return self.save_now(),
            // Scratch has no file to move, so there Ctrl+Shift+S saves the selected text alone.
            Message::SaveAs => {
                return match self.doc {
                    Doc::Scratch if self.editable() => self.pick_selection_path(),
                    _ => self.pick_save_path(),
                };
            }
            Message::SaveAsPicked(_, path) => return self.save_as(path),
            Message::SelectionPicked(_, path, start, text) => {
                return self.save_selection(path, start, text);
            }
            Message::OpenDialog => return self.open_picker(),
            Message::Picker(action) => return self.update_picker(action),
            Message::SwitcherMove(step) if self.picker.is_some() => {
                if let Some(picker) = &mut self.picker {
                    picker.move_selection(step);
                }
            }
            Message::FocusNext { .. } if self.picker.is_some() => {
                return self.update_picker(PickerAction::Complete);
            }
            Message::OpenPath(path) => {
                // A file dropped on Settings opens behind it, so Settings closes to show it.
                self.settings_open = false;
                // A folder is no document: the picker opens on it, to choose a file from.
                if path.is_dir() {
                    return self.open_picker_in(&path);
                }
                return self.open_file(path);
            }
            Message::FileHistory(action) => return self.history_action(action),
            Message::CheckUpdate => {
                if !matches!(
                    self.update_status,
                    Update::Checking | Update::Installing(_) | Update::Installed(_)
                ) {
                    self.update_status = Update::Checking;
                    return off_thread(update::check).map(Message::CheckedUpdate);
                }
            }
            Message::CheckedUpdate(result) => {
                self.update_status = match result {
                    Ok(check) => Update::Checked(check),
                    Err(error) => Update::Failed(error),
                };
            }
            Message::InstallUpdate => {
                if let Update::Checked(Check::Available(release)) = &self.update_status {
                    let release = release.clone();
                    self.update_status = Update::Installing(release.tag.clone());
                    return off_thread(move || update::install(&release))
                        .map(Message::InstalledUpdate);
                }
            }
            Message::InstalledUpdate(result) => {
                if let Update::Installing(tag) = &self.update_status {
                    self.update_status = match result {
                        Ok(()) => Update::Installed(tag.clone()),
                        Err(error) => Update::Failed(error),
                    };
                }
            }
            Message::OpenSettings => {
                self.file_history = HistoryPanel::Closed;
                self.close_panels();
                if std::mem::replace(&mut self.settings_open, true) {
                    return Task::none();
                }
                // Nothing behind the panel keeps the keyboard, so typing reaches only its fields.
                let unfocus = iced::advanced::widget::operate(
                    iced::advanced::widget::operation::focusable::unfocus(),
                );
                return Task::batch([unfocus, self.load_key()]);
            }
            // For a file since given up on: the window was pointed somewhere else.
            Message::Fetched(fetch, _) if fetch != self.fetches => {}
            Message::Fetched(_, fetched) => return self.show_fetched(fetched),
            Message::Reloaded(document, fetched) if document == self.document => {
                self.reloaded(fetched);
            }
            Message::Reloaded(..) => {}
            Message::OpenScratch => return self.open_here(Doc::Scratch),
            Message::SwitcherMove(_) if self.palette.is_some() => {
                return self.update_palette(message);
            }
            Message::OpenPalette | Message::PaletteQuery(_) | Message::PaletteRun(_) => {
                return self.update_palette(message);
            }
            Message::OpenSwitcher
            | Message::SwitcherQuery(_)
            | Message::SwitcherMove(_)
            | Message::SwitcherOpen
            | Message::SwitcherPick(_) => return self.update_switcher(message),
            Message::ReloadFromDisk => {
                if let Doc::Remote { remote, .. } = &self.doc {
                    let reload = self.reload_remote(remote.clone());
                    return Task::batch([reload, iced::widget::operation::focus(EDITOR_ID)]);
                }
                self.reload_file();
                // Clicking the button took the keyboard from the editor; give it back.
                return iced::widget::operation::focus(editor::EDITOR_ID);
            }
            Message::WindowFocused => {
                // Only with nothing of this window's at stake: every edit saved, no rewrite's
                // draft beside the file, no suggestions waiting on its text. Otherwise the next
                // save notices the change, and the status bar offers Reload or Keep mine.
                let settled = self.autosaver.state() == SaveState::Saved
                    && self.original.is_none()
                    && !self.pane.reviewing();
                if let Doc::File { path, .. } = &self.doc
                    && settled
                    && changed_on_disk(path, self.disk_stamp)
                    && self.reload_file()
                {
                    let words = "Reloaded: the file changed on disk (Ctrl+Z undoes)";
                    self.set_notice(Some(status_bar::keys(words)));
                }
            }
            Message::KeepMine => {
                if let Doc::Remote { remote, .. } = &self.doc {
                    return self.keep_mine_on_host(&remote.clone());
                }
                if let Doc::File { path, .. } = &self.doc {
                    // Take the file on disk as seen, so the next save writes over it.
                    self.disk_stamp = DiskStamp::of(path);
                    self.disk_conflict = false;
                    let focus = iced::widget::operation::focus(editor::EDITOR_ID);
                    // One save at a time: a running one is followed by the autosave.
                    if self.autosaver.is_saving() {
                        return focus;
                    }
                    return Task::batch([self.save(Instant::now()), focus]);
                }
            }

            Message::Setting(mut settings) => {
                settings.clamp();
                if let ReadingMode::Comfort { chars } = settings.reading_mode {
                    self.last_comfort_chars = chars;
                }
                self.settings = settings;
                // A test result is about the settings it ran with.
                self.connection = None;
                self.save_settings();
                self.settings_changed();
            }
            Message::Zoom(step) => {
                let mut settings = self.settings.clone();
                settings.font_size += step;
                return self.update(Message::Setting(settings));
            }
            Message::ToggleLineNumbers => {
                self.menu_open = false;
                let mut settings = self.settings.clone();
                settings.line_numbers = !settings.line_numbers;
                return self.update(Message::Setting(settings));
            }
            Message::ToggleWordWrap => {
                self.menu_open = false;
                let mut settings = self.settings.clone();
                settings.word_wrap = !settings.word_wrap;
                return self.update(Message::Setting(settings));
            }
            Message::PollSettings => {
                if let Some((_, shown)) = &self.notice
                    && shown.elapsed() >= NOTICE_TIME
                {
                    self.notice = None;
                }
                let modified = modified_time(&self.paths);
                if modified != self.settings_modified {
                    self.settings_modified = modified;
                    let (settings, warning) = Settings::load(&self.paths.settings_file());
                    self.settings = settings;
                    self.settings_error = warning;
                    self.settings_changed();
                }
            }
            Message::SystemTheme(mode) => {
                self.system_is_dark = mode != iced::theme::Mode::Light;
                self.settings_changed();
            }
            Message::Assistant(action) => return self.update_assistant(action),
            Message::Find(action) => return self.update_find(action),
            Message::Modifiers(modifiers) => self.modifiers = modifiers,
            Message::FocusNext { back: true } => return iced::widget::operation::focus_previous(),
            Message::FocusNext { back: false } => return iced::widget::operation::focus_next(),
        }
        Task::none()
    }

    /// Puts `notice` up in the status bar for `NOTICE_TIME` (`None` takes the last one down).
    pub fn set_notice(&mut self, notice: Option<String>) {
        self.notice = notice.map(|words| (words, Instant::now()));
    }

    /// Follows up an edit to the pane: what changed, or why it couldn't, in the status bar.
    pub fn after_edit(&mut self, edited: Result<bool, String>) {
        match edited {
            Ok(true) => self.text_changed(),
            Ok(false) => {}
            Err(reason) => self.set_notice(Some(reason)),
        }
    }

    pub fn text_changed(&mut self) {
        let now = Instant::now();
        self.autosaver.edited(now);
        self.remember_unsaved();
        self.saving_since.get_or_insert(now);
        self.uncounted_edit = Some(now);
        if self.find.open {
            self.find_again(self.pane.caret());
        }
        self.shift_changes();
        // Undo, redo and a reload can drop a suggestion the change touched.
        self.settle_cards(CardState::Gone(
            "an edit to the text under it dropped it".to_string(),
        ));
    }

    /// Reads this window's file again and shows it (`take_reloaded`), or says why it couldn't.
    /// Returns whether it did.
    fn reload_file(&mut self) -> bool {
        let Doc::File {
            path,
            line_ending,
            bom,
        } = &mut self.doc
        else {
            return false;
        };
        // Noted before the read, as when a file opens (`open_doc`).
        let stamp = DiskStamp::of(path);
        match read_text(path) {
            Ok(file) => {
                *line_ending = file.line_ending;
                *bom = file.bom;
                self.disk_stamp = stamp;
                self.take_reloaded(&file.text);
                true
            }
            Err(error) => {
                self.set_notice(Some(format!("Couldn't reload: {error}")));
                false
            }
        }
    }

    /// Reload: puts `text`, the file as just read again, in place of this window's, as one undo
    /// step, so Ctrl+Z brings this window's text back. Only the part that differs is replaced,
    /// and the caret stays on its text (or goes to the start of the part it was in), so the
    /// view isn't thrown to the end of the file.
    pub fn take_reloaded(&mut self, text: &str) {
        let old = self.pane.model.text();
        if let Some(change) = TextModel::change_between(old, text, old.len()) {
            let caret = self.pane.caret();
            let end = change.at + change.removed.len();
            self.pane.replace(change.at..end, &change.inserted);
            self.pane.put_caret(match caret {
                before if before <= change.at => before,
                after if after >= end => after - change.removed.len() + change.inserted.len(),
                _ => change.at,
            });
        }
        self.text_changed();
        self.autosaver.mark_saved();
        shutdown::forget();
        self.saving_since = None;
        self.disk_conflict = false;
    }

    /// Accepts or rejects suggestions (from the chat, Ctrl+Enter or Ctrl+Backspace, or new chat),
    /// and marks their cards.
    pub fn decide(&mut self, decision: Decision) {
        if !self.editable() {
            return;
        }
        let changed = self.pane.decide(decision);
        self.settle_cards(match decision {
            Decision::AcceptAll => CardState::Accepted,
            Decision::Reject(_) | Decision::RejectAll => CardState::Rejected,
        });
        if changed {
            self.text_changed();
        }
    }

    /// Writes the settings file, unless the user's copy has a mistake (the status bar says so).
    pub fn save_settings(&mut self) {
        self.settings_error = self
            .settings
            .save_unless_broken(&self.paths.settings_file())
            .err();
        self.settings_modified = modified_time(&self.paths);
    }

    fn settings_changed(&mut self) {
        self.autosaver
            .set_delay(Duration::from_millis(self.settings.autosave_delay_ms));
        let dark = match self.settings.theme {
            ThemeSetting::Dark => true,
            ThemeSetting::Light => false,
            ThemeSetting::System => self.system_is_dark,
        };
        self.theme = theme::gruvbox(dark);
    }

    /// Counts the text's words and tokens in the background, as it takes a while on a long text;
    /// `Counted` brings the numbers back.
    pub fn count(&self) -> Task<Message> {
        let text = self.pane.model.text().to_string();
        let document = self.document;
        Task::perform(async move { Counts::of(&text) }, move |counts| {
            Message::Counted(document, counts)
        })
    }

    /// In a JSON, YAML, TOML or INI file or a shell script, checks the text is valid in the
    /// background; `SyntaxChecked` brings any problem back.
    pub fn check_syntax(&self) -> Task<Message> {
        let syntax = self.syntax();
        if matches!(syntax, Syntax::Plain | Syntax::Markdown) {
            return Task::none();
        }
        let text = self.pane.model.text().to_string();
        let document = self.document;
        Task::perform(async move { syntax.problem(&text) }, move |problem| {
            Message::SyntaxChecked(document, problem)
        })
    }

    /// Writes the current text in the background; `Saved` reports back.
    pub fn save(&mut self, now: Instant) -> Task<Message> {
        let generation = self.autosaver.begin(now);
        let text = self.pane.model.text().to_string();
        let data_dir = self.paths.data_dir.clone();
        let view = self.scratch_view();
        let history = self.kept_history();
        let (doc, disk_stamp) = self.saved_to();
        let document = self.document;
        let saved = move |result| Message::Saved(document, generation, result);
        // A file on a host is sent there on a thread of its own, however long its host takes.
        if let Doc::Remote {
            remote,
            line_ending,
            bom,
        } = doc
        {
            let ssh = Ssh::of(&self.paths);
            return off_thread(move || {
                remote_file::save(&ssh, &data_dir, &remote, &text, line_ending, bom, &history)
                    .map(|()| None)
            })
            .map(saved);
        }
        Task::perform(
            async move { write_doc(&doc, text, view, &history, &data_dir, disk_stamp) },
            saved,
        )
    }

    /// Writes the current text now, on this thread, before the window leaves it for another
    /// document (`open_here`), handled as an autosave's result is. Returns whether it worked.
    pub fn save_before_leaving(&mut self) -> bool {
        let generation = self.autosaver.begin(Instant::now());
        let text = self.pane.model.text().to_string();
        let view = self.scratch_view();
        let (doc, disk_stamp) = self.saved_to();
        let history = self.kept_history();
        let result = write_doc(&doc, text, view, &history, &self.paths.data_dir, disk_stamp);
        let written = result.is_ok();
        let _ = self.update(Message::Saved(self.document, generation, result));
        written
    }

    /// Closes the window once the latest text is safely written. If the save failed, the
    /// window stays open and the status bar shows why.
    fn continue_closing(&mut self) -> Task<Message> {
        if !self.editable() || self.autosaver.close_allowed() {
            self.forget_host_file();
            // Let go of the document now: the app may end without dropping it (Lock's drop).
            self._doc_lock = None;
            return window::close(self.main_window);
        }
        if self.autosaver.is_saving() {
            return Task::none();
        }
        self.save(Instant::now())
    }

    pub fn editable(&self) -> bool {
        self.read_only_reason.is_none()
    }

    /// Closes the menu, the picker, the switcher and the palette, so opening one never leaves
    /// another under it taking ↑ and ↓. True if any was open.
    pub fn close_panels(&mut self) -> bool {
        let open = self.menu_open
            || self.context_menu.is_some()
            || self.picker.is_some()
            || self.switcher.is_some()
            || self.palette.is_some();
        self.menu_open = false;
        self.context_menu = None;
        self.picker = None;
        self.switcher = None;
        self.palette = None;
        open
    }

    /// Hands the text autosave hasn't written yet to `shutdown`, for logging out and the like.
    fn remember_unsaved(&self) {
        let (doc, disk_stamp) = self.saved_to();
        shutdown::remember(Unsaved {
            doc,
            text: self.pane.model.text().to_string(),
            view: self.scratch_view(),
            history: self.kept_history(),
            data_dir: self.paths.data_dir.clone(),
            disk_stamp,
        });
    }

    /// Where autosave writes the text, and the file on disk as last seen there: the document, or
    /// while rewriting the draft's own file (which nothing else writes, so it has no stamp).
    fn saved_to(&self) -> (Doc, Option<DiskStamp>) {
        match (&self.original, self.doc.path()) {
            (Some(_), Some(path)) => (Doc::file(draft_path(&self.paths.data_dir, path)), None),
            _ => (self.doc.clone(), self.disk_stamp),
        }
    }

    /// The undo steps to save beside the text: scratch's, and those of a file on a host, kept
    /// with its text for as long as that hasn't reached the host. A file here keeps none.
    fn kept_history(&self) -> Vec<Vec<Change>> {
        match self.doc {
            Doc::Scratch | Doc::Remote { .. } => self.pane.model.history(),
            Doc::File { .. } => Vec::new(),
        }
    }

    /// Keeps where the cursor and the view are in a file, so opening it again comes back to the
    /// same place. Not while rewriting, when the pane shows the draft.
    fn remember_place(&self) {
        if let Some(name) = self.doc.name()
            && self.original.is_none()
        {
            let _ = remember_view(&self.paths.data_dir, &name, self.scratch_view());
        }
    }

    /// Lets go of what's kept on this computer about a file on a host, as the window leaves it
    /// saved. Text that still hasn't reached the host stays.
    fn forget_host_file(&self) {
        if let Doc::Remote { remote, .. } = &self.doc {
            remote_file::forget(&self.paths.data_dir, remote, false);
        }
    }

    pub fn scratch_view(&self) -> ScratchView {
        let position = self.pane.content.cursor().position;
        ScratchView {
            cursor_line: position.line,
            cursor_column: position.column,
            scroll_line: Some(self.pane.content.scroll_line()),
        }
    }

    /// How far `delta` turned the wheel, in notches: right and up. A touchpad says how far the
    /// fingers went in the screen's own pixels, which makes parts of a notch.
    fn wheel_notches(&self, delta: ScrollDelta) -> Vector {
        match delta {
            ScrollDelta::Lines { x, y } => Vector::new(x, y),
            ScrollDelta::Pixels { x, y } => {
                let notch = NOTCH_ROWS * self.settings.font_size * editor::LINE_HEIGHT;
                Vector::new(x, y) * (1.0 / (self.scale * notch))
            }
        }
    }

    /// How many pixels `scroll` moves the view, right and down: as far as the fingers went on a
    /// touchpad. It moves one way at a time, so a swipe down doesn't drift sideways, and by whole
    /// pixels of the screen, which keep the text sharp; the rest is kept for the next one. With
    /// wrapping off, Shift turns the wheel sideways (macOS has done that by itself already).
    fn scroll_pixels(&mut self, scroll: Scroll) -> Vector {
        let row = self.settings.font_size * editor::LINE_HEIGHT;
        let by = match scroll {
            Scroll::Rows(rows) => Vector::new(0.0, rows * row),
            Scroll::Wheel(delta) => {
                let turned = self.wheel_notches(delta) * -(NOTCH_ROWS * row);
                match turned.x.abs() > turned.y.abs() {
                    true => Vector::new(turned.x, 0.0),
                    false if self.modifiers.shift() && !self.settings.word_wrap => {
                        Vector::new(turned.y, 0.0)
                    }
                    false => Vector::new(0.0, turned.y),
                }
            }
        };
        let by = by + self.scroll_rest;
        // The hundredth makes up for sums that fall just short of a whole pixel.
        let whole = |by: f32| ((by * self.scale + 0.01 * by.signum()).trunc()) / self.scale;
        let moved = Vector::new(whole(by.x), whole(by.y));
        self.scroll_rest = by - moved;
        moved
    }

    /// iced puts a restored cursor at the bottom edge of the view; scroll it up to mid-view,
    /// using the window's real `size` (a tiling window manager may have resized it).
    fn scroll_cursor_to_middle(&self, size: Size) -> Task<Message> {
        let line_height = self.settings.font_size * editor::LINE_HEIGHT;
        let text_height =
            size.height - editor::PADDING.top - editor::PADDING.bottom - status_bar::HEIGHT;
        let visible_lines = (text_height / line_height).max(0.0) as usize;
        // Fewer lines than a screen above the cursor means the view hasn't scrolled at all.
        if self.pane.content.cursor().position.line < visible_lines {
            return Task::none();
        }
        let lines = (visible_lines / 2) as i32;
        Task::done(Message::Edit(Action::Scroll { lines }))
    }

    fn subscription(&self) -> Subscription<Message> {
        let keys = event::listen_with(shortcut);
        let mut subscriptions = vec![
            window::close_requests().map(|_| Message::CloseRequested),
            window::close_events().map(|_| Message::WindowClosed),
            match self.settings_open {
                true => keys.filter_map(settings_key),
                false => keys,
            },
            iced::time::every(Duration::from_secs(1)).map(|_| Message::PollSettings),
            iced::system::theme_changes().map(Message::SystemTheme),
        ];
        if window_controls::rounded() {
            subscriptions.push(window::resize_events().map(|_| Message::WindowResized));
        }
        // While anything is waiting to be saved or counted: check the autosave delay and the
        // counts' pause, and animate the dot.
        if self.autosaver.state() != SaveState::Saved || self.uncounted_edit.is_some() {
            subscriptions.push(iced::time::every(Duration::from_millis(50)).map(Message::Tick));
        }
        Subscription::batch(subscriptions)
    }

    fn view(&self, _window: window::Id) -> Element<'_, Message> {
        let show_controls = window_controls::visible(self.settings.window_controls);
        // The page is always inside `responsive`: the status bar fits its path to the width, and
        // the document one inside keeps the editor's state when the pane opens.
        let page = responsive(move |size| {
            let document = responsive(move |size| assistant_view::beside(self, size.width));
            let mut text_area = column![document];
            if self.find.open || self.find.line.is_some() {
                text_area = text_area.push(find_bar::view(self));
            }
            // Settings covers the text area, between the window controls and the status bar,
            // which then says where the settings are saved.
            let (settings, status) = match self.settings_open {
                true => (settings_panel::view(self), settings_panel::status(self)),
                false => (space().into(), status_bar::view(self, size.width)),
            };
            let body = column![stack![text_area, settings], status];
            // Everything that comes and goes keeps its place, left empty while it's hidden: iced
            // keeps a widget's state (focus, selection, scroll offsets) only while the widget
            // tree keeps its shape. So opening Settings or a panel, or hiding the window
            // controls, resets nothing.
            let strip = match show_controls {
                true => window_controls::strip(),
                false => space().into(),
            };
            column![strip, body].into()
        });

        // Each overlay has its own layer over the page.
        let layers = [
            self.menu_open.then(|| status_bar::menu(self)),
            self.context_menu.map(|at| context_menu::view(self, at)),
            self.switcher.as_ref().map(switcher::view),
            self.picker.as_ref().map(picker::view),
            (self.palette.as_ref()).map(|open| palette::view(open, self.syntax())),
        ];
        let page = stack![page].extend(layers.map(|layer| layer.unwrap_or_else(|| space().into())));
        let corner = self.corner();
        // Padded by the edge's width, so the page's own backgrounds stay inside it.
        let page = container(page)
            .padding(corner.min(1.0))
            .style(move |theme: &Theme| {
                let roles = Roles::of(theme);
                // The rounded window gets a hairline edge, or its corners float free of the desktop.
                let edge = Border::default().rounded(corner).color(roles.border);
                container::Style {
                    border: edge.width(if corner > 0.0 { 1 } else { 0 }),
                    ..theme::fill(roles.bg_surface)
                }
            });
        let page = key_guard::guard(page);
        window_controls::with_resize_edges(page.into(), show_controls)
    }
}

impl App {
    /// The document: the editor, with any suggestions and find matches drawn in it, and
    /// Markdown coloured in a .md file.
    pub fn document_view(&self) -> Element<'_, Message> {
        let roles = Roles::of(&self.theme);
        let mut paint = self.pane.suggestion_runs(roles);
        paint.extend(self.find_runs());
        paint.extend(self.pane.other_runs(roles));
        // What the rewrite has changed, lit faintly: put in on the right, taken out on the left.
        let lit = |pane: &Pane, ranges: &[std::ops::Range<usize>], color: iced::Color| {
            let color = color.scale_alpha(CHANGE_ALPHA);
            let runs = pane.widget_ranges(ranges).into_iter();
            runs.map(|(start, end)| PaintRun {
                start,
                end,
                color,
                look: PaintLook::Added,
            })
            .collect::<Vec<_>>()
        };
        paint.extend(lit(&self.pane, &self.changes.added, roles.added));
        let syntax = self.syntax();
        let editable = self.editable();
        let draft = editor::view(
            &self.pane,
            &self.settings,
            editable,
            syntax,
            paint,
            EDITOR_ID,
            // With the assistant open, the pane (beside or over the text) is at the window's edge.
            match self.assistant.open {
                true => 0.0,
                false => window_controls::resize_edge(self.settings.window_controls),
            },
        );
        let Some(original) = &self.original else {
            return draft;
        };
        // The original only scrolls and selects, so its actions go to it, not the draft. It is
        // drawn set aside: on the recessed colour, its text and colours dimmed.
        let original = editor::view(
            original,
            &self.settings,
            false,
            syntax,
            lit(original, &self.changes.removed, roles.removed),
            ORIGINAL_ID,
            0.0,
        )
        .map(|message| match message {
            Message::Edit(action) => Message::Original(action),
            Message::Scroll(scroll) => Message::OriginalScroll(scroll),
            Message::Clip { .. } => Message::OriginalClip,
            // The menu is for the draft: a right click on the original does nothing.
            Message::ContextMenu(_) => Message::Original(Action::Scroll { lines: 0 }),
            other => other,
        });
        row![
            container(original)
                .width(Fill)
                .style(|theme: &Theme| theme::fill(Roles::of(theme).bg_recessed)),
            assistant_view::divider(),
            container(draft).width(Fill),
        ]
        .into()
    }

    /// The kind of text the document is, by its file's extension (or a script's `#!` line):
    /// coloured to match, and for a data file (JSON, YAML, TOML, INI) or a shell script checked
    /// as you type. Scratch is plain or Markdown, as Settings says.
    pub fn syntax(&self) -> Syntax {
        match &self.doc {
            Doc::File { path, .. } => Syntax::of(path, self.pane.model.text()),
            Doc::Remote { remote, .. } => Syntax::of(&remote.as_path(), self.pane.model.text()),
            Doc::Scratch => match self.settings.scratch_syntax {
                ScratchSyntax::Plain => Syntax::Plain,
                ScratchSyntax::Markdown => Syntax::Markdown,
            },
        }
    }

    /// The syntax typing follows at the caret: the language a Markdown code block names (JSON,
    /// YAML, shell) for the lines inside it, else the document's own.
    fn typing_syntax(&self) -> Syntax {
        let syntax = self.syntax();
        if syntax != Syntax::Markdown {
            return syntax;
        }
        fence_language(self.pane.model.text(), self.pane.caret())
            .and_then(Syntax::of_fence)
            .unwrap_or(syntax)
    }
}

/// The editor for `opened`: its text, cursor, view and, for scratch, the undo steps it was left
/// with.
fn pane_for(opened: &OpenedDoc) -> Pane {
    let mut pane = Pane::new(&opened.text);
    pane.model = TextModel::with_history(opened.text.clone(), opened.history.clone());
    if let Some((line, column)) = opened.cursor {
        pane.content.move_to(Cursor {
            position: Position { line, column },
            selection: None,
        });
    }
    if let Some(line) = opened.scroll_line {
        pane.content.scroll_to_line(line);
    }
    pane
}

/// App-wide keys. Up and Down move through the picker's, the switcher's or the palette's list
/// (and in the picker ← and → go up a folder and into one), Enter steps through the find bar's
/// matches (each ignored while its panel is closed), and Tab outside the editor moves between
/// text boxes.
fn shortcut(event: iced::Event, status: event::Status, _window: window::Id) -> Option<Message> {
    let (key, modifiers) = match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            (key, modifiers)
        }
        iced::Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
            return Some(Message::Modifiers(modifiers));
        }
        // A file dropped on the window opens in it, as Ctrl+O would (X11, macOS and Windows;
        // Wayland's drops come from `wayland_drop`).
        iced::Event::Window(window::Event::FileDropped(path)) => {
            return Some(Message::OpenPath(path));
        }
        iced::Event::Window(window::Event::Focused) => return Some(Message::WindowFocused),
        iced::Event::Window(window::Event::Rescaled(scale)) => {
            return Some(Message::Rescaled(scale));
        }
        _ => return None,
    };
    // Ctrl+Enter accepts every suggested edit, Ctrl+Backspace rejects the current one, and
    // Ctrl+Shift+Backspace rejects them all. The editor and the message box leave these keys
    // alone while any wait. Ctrl+Shift+Enter is the editor's (Markdown task boxes).
    if modifiers.command() && status == event::Status::Ignored {
        let all = modifiers.shift();
        let decision = match key.as_ref() {
            keyboard::Key::Named(keyboard::key::Named::Enter) if !all => Some(Decision::AcceptAll),
            keyboard::Key::Named(keyboard::key::Named::Backspace) if all => {
                Some(Decision::RejectAll)
            }
            keyboard::Key::Named(keyboard::key::Named::Backspace) => Some(Decision::Reject(None)),
            _ => None,
        };
        if let Some(decision) = decision {
            return Some(Message::Decide(decision));
        }
    }
    match key {
        keyboard::Key::Named(keyboard::key::Named::Escape) => return Some(Message::CloseMenu),
        // Next and previous match, bar open or closed (⌘G does the same on macOS).
        keyboard::Key::Named(keyboard::key::Named::F3) => {
            return Some(Message::Find(FindAction::Next {
                back: modifiers.shift(),
            }));
        }
        // Not an Enter the editor or a text box has already taken.
        keyboard::Key::Named(keyboard::key::Named::Enter) if status == event::Status::Ignored => {
            let shift = modifiers.shift();
            return Some(Message::EnterKey { shift });
        }
        keyboard::Key::Named(keyboard::key::Named::Tab) if status == event::Status::Ignored => {
            let back = modifiers.shift();
            return Some(Message::FocusNext { back });
        }
        keyboard::Key::Named(keyboard::key::Named::ArrowUp) => {
            return Some(Message::SwitcherMove(-1));
        }
        keyboard::Key::Named(keyboard::key::Named::ArrowDown) => {
            return Some(Message::SwitcherMove(1));
        }
        // The Ctrl+O picker's way in and out of folders; with no picker open they do nothing.
        keyboard::Key::Named(keyboard::key::Named::ArrowRight) if modifiers.is_empty() => {
            return Some(Message::Picker(PickerAction::Into));
        }
        keyboard::Key::Named(keyboard::key::Named::ArrowLeft) if modifiers.is_empty() => {
            return Some(Message::Picker(PickerAction::Up));
        }
        _ => {}
    }
    // Go to line is ⌃G on macOS, as in VS Code there, since ⌘G is the next find match.
    #[cfg(target_os = "macos")]
    if modifiers.control() && key.as_ref() == keyboard::Key::Character("g") {
        return Some(Message::Find(FindAction::OpenLine));
    }
    if !modifiers.command() {
        return None;
    }
    // Ctrl+1 to Ctrl+9 open the switcher's numbered rows (ignored while it's closed).
    if let keyboard::Key::Character(digit) = key.as_ref()
        && let Ok(row @ 1..=9) = digit.parse::<usize>()
    {
        return Some(Message::SwitcherPick(row));
    }
    match key.as_ref() {
        keyboard::Key::Character(",") => Some(Message::OpenSettings),
        keyboard::Key::Character("0") => Some(Message::OpenScratch),
        keyboard::Key::Character("p" | "P") if modifiers.shift() => Some(Message::OpenPalette),
        keyboard::Key::Character("p") => Some(Message::OpenSwitcher),
        keyboard::Key::Character("l" | "L") if modifiers.shift() => {
            Some(Message::ToggleLineNumbers)
        }
        keyboard::Key::Character("l") => Some(Message::Assistant(AssistantAction::Toggle)),
        keyboard::Key::Character("e" | "E") if modifiers.shift() => Some(Message::ToggleWordWrap),
        keyboard::Key::Character("w" | "W") => Some(Message::CloseRequested),
        keyboard::Key::Character("s" | "S") if modifiers.shift() => Some(Message::SaveAs),
        keyboard::Key::Character("s" | "S") => Some(Message::Save),
        keyboard::Key::Character("o") => Some(Message::OpenDialog),
        keyboard::Key::Character("r" | "R") if modifiers.shift() => Some(Message::ResetRewrite),
        keyboard::Key::Character("r") => Some(Message::ToggleRewrite),
        keyboard::Key::Character("n") => Some(Message::NewFile),
        keyboard::Key::Character("f" | "F") if modifiers.shift() => {
            Some(Message::Find(FindAction::OpenReplace))
        }
        keyboard::Key::Character("f" | "F") => Some(Message::Find(FindAction::Open)),
        keyboard::Key::Character("g") if !cfg!(target_os = "macos") => {
            Some(Message::Find(FindAction::OpenLine))
        }
        keyboard::Key::Character("=" | "+") => Some(Message::Zoom(1.0)),
        keyboard::Key::Character("-") => Some(Message::Zoom(-1.0)),
        // macOS's own: ⌘M minimizes, and ⌘G and ⇧⌘G step through the matches like F3.
        keyboard::Key::Character("m") if cfg!(target_os = "macos") => Some(Message::Minimize),
        keyboard::Key::Character("g") if cfg!(target_os = "macos") => {
            Some(Message::Find(FindAction::Next {
                back: modifiers.shift(),
            }))
        }
        _ => None,
    }
}

/// The keys that still work while Settings is open: Esc and Ctrl+, close it, Ctrl+W closes the
/// window and ⌘M (macOS) minimizes it, and the zoom keys, Ctrl+Shift+L and Ctrl+Shift+E change a setting the
/// panel shows. The rest would act on the document behind it.
fn settings_key(message: Message) -> Option<Message> {
    match message {
        Message::OpenSettings => Some(Message::CloseMenu),
        Message::CloseMenu
        | Message::CloseRequested
        | Message::Minimize
        | Message::Zoom(_)
        | Message::ToggleLineNumbers
        | Message::ToggleWordWrap
        | Message::OpenPath(_)
        | Message::Rescaled(_)
        | Message::Modifiers(_) => Some(message),
        _ => None,
    }
}

fn modified_time(paths: &Paths) -> Option<SystemTime> {
    std::fs::metadata(paths.settings_file())
        .and_then(|meta| meta.modified())
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::rewrite::read_draft;
    use crate::core::scratch::{ScratchState, scratch_open_elsewhere};
    use crate::core::text_file::LineEnding;
    use crate::ui::text_editor::Content;
    use iced::widget::text_editor::Motion;
    use std::path::Path;

    #[test]
    fn restored_cursor_after_a_multi_byte_character_can_be_typed_at() {
        let mut first: Content = Content::with_text("café");
        first.perform(Action::Move(Motion::End));
        let view = ScratchView {
            cursor_line: 0,
            cursor_column: first.cursor().position.column,
            scroll_line: None,
        };
        let scratch = ScratchState {
            text: "café".to_string(),
            view,
        };
        let (line, column) = scratch.cursor();
        let mut second: Content = Content::with_text("café");
        second.move_to(Cursor {
            position: Position { line, column },
            selection: None,
        });
        second.perform(Action::Edit(Edit::Insert('!')));
        assert_eq!(second.text(), "café!");
    }

    /// What `shortcut` makes of a press of `key` (`modified_key` with Shift's change) that no
    /// widget took.
    fn shortcut_for(
        key: &str,
        modified_key: &str,
        modifiers: keyboard::Modifiers,
    ) -> Option<Message> {
        use keyboard::key::{NativeCode, Physical};
        let event = iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Character(key.into()),
            modified_key: keyboard::Key::Character(modified_key.into()),
            physical_key: Physical::Unidentified(NativeCode::Unidentified),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        });
        shortcut(event, event::Status::Ignored, window::Id::unique())
    }

    #[test]
    fn ctrl_shift_l_toggles_line_numbers_and_ctrl_l_the_assistant() {
        // iced gives the key without Shift's change ("l"), and `modified_key` with it ("L").
        let press = |modifiers| shortcut_for("l", "L", modifiers);
        let toggle = press(keyboard::Modifiers::COMMAND | keyboard::Modifiers::SHIFT);
        assert!(matches!(toggle, Some(Message::ToggleLineNumbers)));
        // It works with Settings open too, which shows the setting.
        assert!(matches!(
            toggle.and_then(settings_key),
            Some(Message::ToggleLineNumbers)
        ));
        assert!(matches!(
            press(keyboard::Modifiers::COMMAND),
            Some(Message::Assistant(AssistantAction::Toggle))
        ));
    }

    #[test]
    fn ctrl_shift_e_toggles_word_wrap_even_with_settings_open() {
        let press = shortcut_for(
            "e",
            "E",
            keyboard::Modifiers::COMMAND | keyboard::Modifiers::SHIFT,
        );
        assert!(matches!(press, Some(Message::ToggleWordWrap)));
        assert!(matches!(
            press.and_then(settings_key),
            Some(Message::ToggleWordWrap)
        ));
        let (_dir, _paths, mut app, _scratch) = scratch_window("");
        assert!(app.settings.word_wrap);
        let _ = app.update(Message::ToggleWordWrap);
        assert!(!app.settings.word_wrap);
        let _ = app.update(Message::ToggleWordWrap);
        assert!(app.settings.word_wrap);
    }

    #[test]
    fn ctrl_comma_opens_settings_and_closes_them_again() {
        let press = shortcut_for(",", ",", keyboard::Modifiers::COMMAND);
        assert!(matches!(press, Some(Message::OpenSettings)));
        assert!(matches!(
            press.and_then(settings_key),
            Some(Message::CloseMenu)
        ));
    }

    fn file_doc(path: &Path) -> Doc {
        Doc::file(path.to_path_buf())
    }

    /// A scratch window over folders in a temp dir, with `typed` typed into it, and a file
    /// `notes.md` beside it to open.
    fn scratch_window(typed: &str) -> (tempfile::TempDir, Paths, App, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::under(dir.path());
        let notes = dir.path().join("notes.md");
        std::fs::write(&notes, "# notes\r\n").unwrap();
        let (mut app, _) = App::with_paths(Doc::Scratch, paths.clone());
        for letter in typed.chars() {
            let _ = app.update(Message::Edit(Action::Edit(Edit::Insert(letter))));
        }
        (dir, paths, app, notes)
    }

    #[test]
    fn typing_in_a_markdown_code_block_follows_the_blocks_language() {
        let (_dir, _paths, mut app, _notes) = scratch_window("");
        app.settings.scratch_syntax = ScratchSyntax::Markdown;
        for letter in "```json".chars() {
            let _ = app.update(Message::Edit(Action::Edit(Edit::Insert(letter))));
        }
        let _ = app.update(Message::NewLine { shift: false });
        let _ = app.update(Message::Edit(Action::Edit(Edit::Insert('{'))));
        let _ = app.update(Message::NewLine { shift: false });
        assert_eq!(app.pane.model.text(), "```json\n{\n    \n}\n```");
        // Outside the block, nothing closes itself.
        let after = app.pane.model.text().len();
        app.pane.put_caret(after);
        let _ = app.update(Message::Edit(Action::Edit(Edit::Insert('('))));
        assert_eq!(app.pane.model.text(), "```json\n{\n    \n}\n```(");
    }

    #[test]
    fn the_assistant_is_told_an_ssh_config_is_one() {
        // Only the folder says so, which the file's name alone leaves out.
        let (dir, _paths, mut app, _notes) = scratch_window("");
        let config = dir.path().join(".ssh/config");
        std::fs::create_dir(dir.path().join(".ssh")).unwrap();
        std::fs::write(&config, "Host web1\n").unwrap();
        let _ = app.update(Message::OpenPath(config));
        let snapshot = app.snapshot();
        assert_eq!(snapshot.file.as_deref(), Some("config"));
        assert_eq!(snapshot.syntax, Syntax::SshConfig);
    }

    #[test]
    fn a_revised_suggestion_replaces_the_waiting_one_and_its_card() {
        let (_dir, _paths, mut app, _notes) = scratch_window("Stay cold.");
        let suggestion = |at: usize, find: &str, replace: &str| crate::ai::tools::Suggestion {
            at,
            find: find.to_string(),
            replace: replace.to_string(),
            why: String::new(),
        };
        app.assistant.conversation.new_suggestions = vec![suggestion(5, "cold", "warm")];
        app.show_suggestions();
        let waiting = app.snapshot().waiting;
        assert_eq!((waiting.len(), app.assistant.cards.len()), (1, 1));
        // The model revises it: the old suggestion and its card go, the new ones take their place.
        app.assistant.conversation.withdrawn = vec![waiting[0].id];
        app.assistant.conversation.new_suggestions = vec![suggestion(5, "cold", "hot")];
        app.show_suggestions();
        let waiting = app.snapshot().waiting;
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].replace, "hot");
        assert_eq!(app.assistant.cards.len(), 1);
        assert_eq!(app.assistant.cards[0].suggestion.replace, "hot");
        // Withdrawing alone takes the suggestion and its card away.
        app.assistant.conversation.withdrawn = vec![waiting[0].id];
        app.show_suggestions();
        assert!(app.snapshot().waiting.is_empty());
        assert!(app.assistant.cards.is_empty());
        assert_eq!(app.pane.model.text(), "Stay cold.");
    }

    #[test]
    fn restore_is_explicit_undoable_and_obeys_disk_conflicts() {
        let (_dir, paths, mut app, notes) = scratch_window("");
        let _ = app.update(Message::OpenSettings);
        let _ = app.history_action(HistoryAction::Enable);
        assert!(!paths.data_dir.join("recovery").exists());
        let _ = app.update(Message::OpenPath(notes.clone()));
        let _ = app.update(Message::OpenSettings);
        let _ = app.history_action(HistoryAction::View);
        let _ = app.history_action(HistoryAction::Enable);
        let _ = app.update(Message::CloseMenu);
        let _ = app.update(Message::Edit(Action::Edit(Edit::Insert('!'))));
        assert!(app.save_before_leaving());
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "!# notes\r\n");
        let _ = app.update(Message::OpenSettings);
        let _ = app.history_action(HistoryAction::View);
        assert_eq!(app.pane.model.text(), "!# notes\n");
        let _ = app.history_action(HistoryAction::Restore(0));
        assert_eq!(app.pane.model.text(), "# notes\n");
        assert!(app.autosaver.pending());
        assert!(app.save_before_leaving());
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "# notes\r\n");
        let _ = app.update(Message::Undo);
        assert_eq!(app.pane.model.text(), "!# notes\n");
        assert!(app.save_before_leaving());
        let _ = app.update(Message::OpenSettings);
        let _ = app.history_action(HistoryAction::View);
        std::fs::write(&notes, "external").unwrap();
        let _ = app.history_action(HistoryAction::Restore(0));
        assert_eq!(app.pane.model.text(), "!# notes\n");
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "external");
    }

    #[test]
    fn restore_after_reopening_recovers_the_original_breaks_and_mark() {
        let (_dir, paths, mut app, notes) = scratch_window("");
        let original = "\u{feff}one\r\ntwo\n";
        std::fs::write(&notes, original).unwrap();
        crate::core::recovery::enable(&paths.data_dir, &notes).unwrap();
        crate::core::recovery::remember(&paths.data_dir, &notes, "after", None).unwrap();
        std::fs::write(&notes, "after").unwrap();
        let _ = app.update(Message::OpenPath(notes.clone()));
        let _ = app.update(Message::OpenSettings);
        let _ = app.history_action(HistoryAction::View);
        let _ = app.history_action(HistoryAction::Restore(0));
        assert!(app.save_before_leaving());
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), original);
    }

    #[test]
    fn installing_keeps_the_window_and_status_through_settings_changes() {
        let (_dir, _paths, mut app, _) = scratch_window("keep me");
        app.update_status = Update::Installing("v1.0.0".into());
        for message in [
            Message::CheckUpdate,
            Message::InstallUpdate,
            Message::CloseRequested,
            Message::CloseMenu,
        ] {
            let _ = app.update(message);
            assert!(matches!(app.update_status, Update::Installing(_)));
            assert!(!app.closing);
        }
        let _ = app.update(Message::InstalledUpdate(Ok(())));
        let _ = app.update(Message::OpenSettings);
        assert!(matches!(app.update_status, Update::Installed(_)));
        assert_eq!(app.pane.model.text(), "keep me");
        assert!(!app.closing);
    }

    #[test]
    fn a_file_dropped_on_settings_opens_and_closes_settings() {
        let (_dir, _paths, mut app, notes) = scratch_window("");
        let _ = app.update(Message::OpenSettings);
        let dropped = shortcut(
            iced::Event::Window(window::Event::FileDropped(notes.clone())),
            event::Status::Ignored,
            app.main_window,
        );
        let message = dropped
            .and_then(settings_key)
            .expect("a drop gets past Settings");
        let _ = app.update(message);
        assert!(!app.settings_open);
        assert!(matches!(&app.doc, Doc::File { path, .. } if *path == notes));
    }

    #[test]
    fn opening_from_scratch_saves_it_and_shows_the_file_in_its_place() {
        let (_dir, paths, mut app, notes) = scratch_window("hello");
        // Typed inside the autosave pause: nothing is on disk yet.
        assert!(app.autosaver.pending());
        let _ = app.update(Message::OpenPath(notes.clone()));
        let scratch = ScratchState::load(&paths.data_dir).unwrap();
        assert_eq!(scratch.text, "hello");
        assert_eq!(scratch.cursor(), (0, 5));
        // Scratch's lock went with it, so the next scratch window can edit it.
        assert!(!scratch_open_elsewhere(&paths.data_dir));
        assert!(matches!(
            &app.doc,
            Doc::File { path, line_ending: LineEnding::CrLf, .. } if *path == notes
        ));
        assert_eq!(status_bar::title(&app.doc), "notes.md");
        assert_eq!(app.pane.model.text(), "# notes\n");
        assert!(app.editable());
        assert_eq!(app.autosaver.state(), SaveState::Saved);
        assert_eq!(app.recent, vec![notes.clone()]);
    }

    #[test]
    fn scratchs_undo_history_stays_out_of_the_file() {
        let (_dir, _paths, mut app, notes) = scratch_window("scratch text");
        let _ = app.update(Message::OpenPath(notes.clone()));
        let _ = app.update(Message::Undo);
        assert_eq!(app.pane.model.text(), "# notes\n");
        assert!(!app.autosaver.pending(), "nothing for the file to save");
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "# notes\r\n");
    }

    #[test]
    fn a_failed_scratch_save_keeps_the_window_on_scratch() {
        let (_dir, paths, mut app, notes) = scratch_window("keep me");
        // A folder where scratch's text goes makes every save of it fail.
        std::fs::create_dir_all(crate::core::scratch::scratch_text_path(&paths.data_dir)).unwrap();
        let _ = app.update(Message::OpenPath(notes.clone()));
        assert!(matches!(app.doc, Doc::Scratch));
        assert_eq!(app.pane.model.text(), "keep me");
        assert!(matches!(app.autosaver.state(), SaveState::Failed(_)));
        // The file wasn't claimed, so another window can still edit it.
        let other = open_doc(file_doc(&notes), &paths);
        assert!(other.read_only_reason.is_none());
    }

    #[test]
    fn opening_waits_for_an_autosave_already_running() {
        let (_dir, paths, mut app, notes) = scratch_window("a");
        let generation = app.autosaver.begin(Instant::now());
        let _ = app.update(Message::OpenPath(notes.clone()));
        assert!(matches!(app.doc, Doc::Scratch));
        let _ = app.update(Message::Edit(Action::Edit(Edit::Insert('b'))));
        let _ = app.update(Message::Saved(0, generation, Ok(None)));
        assert!(matches!(&app.doc, Doc::File { path, .. } if *path == notes));
        assert_eq!(ScratchState::load(&paths.data_dir).unwrap().text, "ab");
    }

    #[test]
    fn save_as_from_scratch_waits_for_an_autosave_already_running() {
        let (dir, paths, mut app, _notes) = scratch_window("a");
        let generation = app.autosaver.begin(Instant::now());
        let saved = dir.path().join("saved.txt");
        let _ = app.update(Message::SaveAsPicked(0, saved.clone()));
        assert!(
            matches!(app.doc, Doc::Scratch),
            "not while scratch is being written"
        );
        // The autosave lands, with the text as it was when it began.
        ScratchState {
            text: "a".to_string(),
            view: app.scratch_view(),
        }
        .save(&paths.data_dir)
        .unwrap();
        let _ = app.update(Message::Saved(0, generation, Ok(None)));
        assert!(matches!(&app.doc, Doc::File { path, .. } if *path == saved));
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), "a");
        assert_eq!(ScratchState::load(&paths.data_dir).unwrap().text, "");
    }

    #[test]
    fn a_new_scratch_window_can_undo_what_the_last_one_typed() {
        let (_dir, paths, mut app, _notes) = scratch_window("typed");
        // Enter ends the typing step, so undo takes back only the line break.
        let _ = app.update(Message::NewLine { shift: false });
        assert!(app.save_before_leaving());
        let mut pane = pane_for(&open_doc(Doc::Scratch, &paths));
        assert_eq!(pane.model.text(), "typed\n");
        assert!(pane.undo());
        assert_eq!(pane.model.text(), "typed");
    }

    /// A window on a fresh untitled file, as Ctrl+N's new window opens.
    fn untitled_window() -> (tempfile::TempDir, Paths, App, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::under(dir.path());
        let draft = untitled::start(&paths.data_dir).unwrap();
        let (app, _) = App::with_paths(file_doc(&draft), paths.clone());
        (dir, paths, app, draft)
    }

    #[test]
    fn an_untitled_window_is_called_untitled_and_save_as_replaces_its_file() {
        let (dir, _paths, mut app, draft) = untitled_window();
        assert_eq!(app.untitled_number(), Some(1));
        assert_eq!(app.title(window::Id::unique()), "Untitled 1");
        let _ = app.update(Message::Edit(Action::Edit(Edit::Insert('a'))));
        let saved = dir.path().join("saved.txt");
        let _ = app.update(Message::SaveAsPicked(app.document, saved.clone()));
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), "a");
        assert!(!draft.exists(), "the text lives in the saved file now");
        assert_eq!(app.untitled_number(), None);
        assert!(matches!(&app.doc, Doc::File { path, .. } if *path == saved));
    }

    #[test]
    fn closing_an_untitled_window_keeps_typed_text_and_drops_an_empty_file() {
        let (_dir, _paths, mut empty, draft) = untitled_window();
        let _ = empty.update(Message::CloseRequested);
        let _ = empty.update(Message::WindowClosed);
        assert!(!draft.exists());
        let (_dir, _paths, mut typed, draft) = untitled_window();
        let _ = typed.update(Message::Edit(Action::Edit(Edit::Insert('a'))));
        // The save a close waits for, which tests run by hand.
        assert!(typed.save_before_leaving());
        let _ = typed.update(Message::CloseRequested);
        let _ = typed.update(Message::WindowClosed);
        assert_eq!(std::fs::read_to_string(&draft).unwrap(), "a");
    }

    #[test]
    fn saving_scratch_to_a_file_leaves_scratch_empty_with_its_text_one_undo_away() {
        let (dir, paths, mut app, _notes) = scratch_window("typed");
        let _ = app.update(Message::SaveAsPicked(0, dir.path().join("saved.txt")));
        let mut pane = pane_for(&open_doc(Doc::Scratch, &paths));
        assert_eq!(pane.model.text(), "");
        assert!(pane.undo());
        assert_eq!(pane.model.text(), "typed");
        // The typing autosave hadn't written yet went to the file, so the end of the app has
        // nothing left to write back into scratch.
        assert!(!shutdown::remembers(&paths.data_dir));
    }

    #[test]
    fn saving_a_selection_moves_it_to_a_file_and_opens_that_file() {
        let (dir, paths, mut app, _notes) = scratch_window("one two three");
        let saved = dir.path().join("two.md");
        let picked = Message::SelectionPicked(0, saved.clone(), 4, "two ".to_string());
        let _ = app.update(picked);
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), "two ");
        // The window is on the new file, which it can edit.
        assert!(matches!(&app.doc, Doc::File { path, .. } if *path == saved));
        assert_eq!(app.pane.model.text(), "two ");
        assert!(app.editable());
        // Scratch keeps the rest, with the text that left one undo step away.
        let mut pane = pane_for(&open_doc(Doc::Scratch, &paths));
        assert_eq!(pane.model.text(), "one three");
        assert!(pane.undo());
        assert_eq!(pane.model.text(), "one two three");
    }

    #[test]
    fn opening_a_saved_selection_waits_for_an_autosave_already_running() {
        let (dir, paths, mut app, _notes) = scratch_window("one two three");
        let generation = app.autosaver.begin(Instant::now());
        let saved = dir.path().join("two.md");
        let picked = Message::SelectionPicked(0, saved.clone(), 4, "two ".to_string());
        let _ = app.update(picked);
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), "two ");
        assert!(matches!(app.doc, Doc::Scratch));
        assert_eq!(app.pane.model.text(), "one three");
        let _ = app.update(Message::Saved(0, generation, Ok(None)));
        assert!(matches!(&app.doc, Doc::File { path, .. } if *path == saved));
        assert_eq!(
            ScratchState::load(&paths.data_dir).unwrap().text,
            "one three"
        );
    }

    #[test]
    fn a_selection_stays_in_scratch_unless_its_file_was_written() {
        let (dir, paths, mut app, notes) = scratch_window("one two three");
        // Typing while the dialog was open moved the text that was selected.
        let saved = dir.path().join("two.md");
        let _ = app.update(Message::SelectionPicked(
            0,
            saved.clone(),
            5,
            "two ".to_string(),
        ));
        assert!(!saved.exists());
        // A file open in another window isn't written over.
        let _other = open_doc(file_doc(&notes), &paths);
        let _ = app.update(Message::SelectionPicked(
            0,
            notes.clone(),
            4,
            "two ".to_string(),
        ));
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "# notes\r\n");
        assert_eq!(app.pane.model.text(), "one two three");
        // With nothing selected, Ctrl+Shift+S says so rather than saving all of scratch.
        let _ = app.update(Message::SaveAs);
        assert!(
            app.notice
                .as_ref()
                .unwrap()
                .0
                .starts_with("Select the text")
        );
    }

    #[test]
    fn a_file_window_saves_its_file_and_switches_too() {
        let (dir, paths, mut app, notes) = scratch_window("in scratch");
        let _ = app.update(Message::OpenPath(notes.clone()));
        let _ = app.update(Message::Edit(Action::Edit(Edit::Insert('!'))));
        let other = dir.path().join("other.txt");
        let _ = app.update(Message::OpenPath(other.clone()));
        // Typed inside the autosave pause, and kept with the file's line ending.
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "!# notes\r\n");
        assert!(matches!(&app.doc, Doc::File { path, .. } if *path == other));
        // notes.md's lock went with it.
        let again = open_doc(file_doc(&notes), &paths);
        assert!(again.read_only_reason.is_none());
        drop(again);
        // Ctrl+0 brings scratch back here, where it was left.
        let _ = app.update(Message::OpenScratch);
        assert!(matches!(app.doc, Doc::Scratch));
        assert_eq!(app.pane.model.text(), "in scratch");
        assert_eq!(app.pane.content.cursor().position.column, 10);
    }

    #[test]
    fn opening_the_shown_file_or_over_a_disk_conflict_stays_put() {
        let (dir, _paths, mut app, notes) = scratch_window("");
        let _ = app.update(Message::OpenPath(notes.clone()));
        let _ = app.update(Message::Edit(Action::Edit(Edit::Insert('!'))));
        let _ = app.update(Message::OpenPath(notes.clone()));
        assert!(app.autosaver.pending(), "its own file: nothing happens");
        assert!(app.notice.is_none());
        // Someone else changes the file, so the autosave is refused.
        std::fs::write(&notes, "theirs").unwrap();
        assert!(!app.save_before_leaving());
        assert!(app.disk_conflict);
        let _ = app.update(Message::OpenPath(dir.path().join("other.txt")));
        assert!(matches!(&app.doc, Doc::File { path, .. } if *path == notes));
        assert_eq!(app.pane.model.text(), "!# notes\n");
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "theirs");
        assert!(app.notice.is_some());
    }

    #[test]
    fn a_number_opens_its_switcher_row_until_something_is_typed() {
        let (_dir, _paths, mut app, notes) = scratch_window("");
        std::fs::write(
            app.paths.data_dir.join("recent.txt"),
            notes.display().to_string(),
        )
        .unwrap();
        let _ = app.update(Message::OpenSwitcher);
        let _ = app.update(Message::SwitcherQuery("n".to_string()));
        let _ = app.update(Message::SwitcherQuery("n1".to_string()));
        assert!(matches!(app.doc, Doc::Scratch), "typed, so it searches");
        let _ = app.update(Message::SwitcherQuery(String::new()));
        let _ = app.update(Message::SwitcherQuery("1".to_string()));
        assert!(matches!(&app.doc, Doc::File { path, .. } if *path == notes));
        assert!(app.switcher.is_none());
        // Ctrl+number works with a search typed; row 0 is scratch.
        let _ = app.update(Message::OpenSwitcher);
        let _ = app.update(Message::SwitcherQuery("zzz".to_string()));
        let _ = app.update(Message::SwitcherPick(0));
        assert!(matches!(app.doc, Doc::Scratch));
    }

    #[test]
    fn ctrl_and_a_digit_picks_a_switcher_row_and_ctrl_0_is_scratch() {
        let press = |digit, modifiers| shortcut_for(digit, digit, modifiers);
        let command = keyboard::Modifiers::COMMAND;
        assert!(matches!(
            press("3", command),
            Some(Message::SwitcherPick(3))
        ));
        assert!(matches!(press("0", command), Some(Message::OpenScratch)));
        assert!(press("3", keyboard::Modifiers::empty()).is_none());
    }

    #[test]
    fn the_palette_runs_a_json_tool_and_ctrl_shift_p_opens_it() {
        let (dir, _paths, mut app, _notes) = scratch_window("");
        let data = dir.path().join("export.json");
        std::fs::write(&data, "{ \"a\": [1, 2] }").unwrap();
        let _ = app.update(Message::OpenPath(data));
        let _ = app.update(Message::OpenPalette);
        let _ = app.update(Message::SwitcherMove(1));
        let _ = app.update(Message::PaletteRun(app.palette.as_ref().unwrap().selected));
        assert_eq!(
            app.pane.model.text(),
            r#"{"a":[1,2]}"#,
            "Minify, the second tool"
        );
        assert!(app.palette.is_none());
        let shift = keyboard::Modifiers::COMMAND | keyboard::Modifiers::SHIFT;
        let pressed = shortcut_for("P", "P", shift);
        assert!(matches!(pressed, Some(Message::OpenPalette)));
    }

    #[test]
    fn opening_a_panel_closes_the_one_under_it() {
        let (_dir, _paths, mut app, _notes) = scratch_window("");
        let _ = app.update(Message::OpenDialog);
        let _ = app.update(Message::OpenSwitcher);
        assert!(app.picker.is_none() && app.switcher.is_some());
        let _ = app.update(Message::OpenPalette);
        assert!(app.switcher.is_none() && app.palette.is_some());
        let _ = app.update(Message::OpenDialog);
        assert!(app.palette.is_none() && app.picker.is_some());
        let _ = app.update(Message::OpenSettings);
        assert!(app.picker.is_none() && app.settings_open);
    }

    #[test]
    fn a_save_dialog_answered_after_a_switch_is_dropped() {
        // Save as asked in scratch, answered once notes.md has taken its place.
        let (dir, paths, mut app, notes) = scratch_window("from scratch");
        let asked = app.document;
        let _ = app.update(Message::OpenPath(notes.clone()));
        let picked = dir.path().join("picked.txt");
        let _ = app.update(Message::SaveAsPicked(asked, picked.clone()));
        assert!(!picked.exists());
        assert!(matches!(&app.doc, Doc::File { path, .. } if *path == notes));
        // Asked in notes.md, answered back in scratch: scratch isn't moved or emptied.
        let asked = app.document;
        let _ = app.update(Message::OpenScratch);
        let _ = app.update(Message::SaveAsPicked(asked, picked.clone()));
        assert!(!picked.exists());
        assert!(matches!(app.doc, Doc::Scratch));
        assert_eq!(app.pane.model.text(), "from scratch");
        assert_eq!(
            ScratchState::load(&paths.data_dir).unwrap().text,
            "from scratch"
        );
        // An answer for the document shown still works.
        let _ = app.update(Message::SaveAsPicked(app.document, picked.clone()));
        assert_eq!(std::fs::read_to_string(&picked).unwrap(), "from scratch");
    }

    #[test]
    fn a_file_changed_on_disk_is_reloaded_on_focus_when_nothing_is_unsaved() {
        let (_dir, _paths, mut app, notes) = scratch_window("");
        let _ = app.update(Message::OpenPath(notes.clone()));
        std::fs::write(&notes, "theirs\n").unwrap();
        let _ = app.update(Message::WindowFocused);
        assert_eq!(app.pane.model.text(), "theirs\n");
        assert_eq!(app.pane.caret(), 0, "the caret is where it was");
        assert_eq!(app.autosaver.state(), SaveState::Saved);
        // Ctrl+Z brings back what the window showed.
        let _ = app.update(Message::Undo);
        assert_eq!(app.pane.model.text(), "# notes\n");
        let _ = app.update(Message::Redo);
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_secs(60)));
        // With an edit not saved yet the file is left for the save to notice.
        let _ = app.update(Message::Edit(Action::Edit(Edit::Insert('!'))));
        std::fs::write(&notes, "theirs again\n").unwrap();
        let _ = app.update(Message::WindowFocused);
        assert!(app.pane.model.text().contains('!'));
    }

    #[test]
    fn a_save_of_the_document_left_doesnt_touch_the_next_ones() {
        let (_dir, _paths, mut app, notes) = scratch_window("");
        let _ = app.update(Message::OpenPath(notes.clone()));
        let _ = app.update(Message::Edit(Action::Edit(Edit::Insert('!'))));
        // Someone else changes the file, so the save is refused, and no retry starts over it.
        std::fs::write(&notes, "theirs").unwrap();
        assert!(!app.save_before_leaving());
        let _ = app.update(Message::Tick(Instant::now() + Duration::from_secs(60)));
        assert!(!app.autosaver.is_saving());
        // A save running when Keep mine is chosen: Keep mine doesn't start a second one.
        let file = app.document;
        let running = app.autosaver.begin(Instant::now());
        let _ = app.update(Message::KeepMine);
        let refused = Err("Save failed: changed on disk".to_string());
        let _ = app.update(Message::Saved(file, running, refused));
        assert!(!app.disk_conflict && !app.autosaver.is_saving());
        let _ = app.update(Message::OpenScratch);
        assert!(matches!(app.doc, Doc::Scratch));
        // Typed in scratch, then a save of notes.md lands late: scratch's edits still count.
        for letter in "abcdefg".chars() {
            let _ = app.update(Message::Edit(Action::Edit(Edit::Insert(letter))));
        }
        // (notes.md's generations count its own edits, which may well be more.)
        let _ = app.update(Message::Saved(file, 100, Ok(None)));
        assert!(app.autosaver.pending());
        assert_eq!(app.autosaver.state(), SaveState::Saving);
    }

    #[test]
    fn a_pending_open_ends_with_a_close_or_the_shown_document() {
        let (_dir, _paths, mut app, notes) = scratch_window("a");
        // Waiting on a save, then closing, which fails: the window stays, and on scratch.
        let running = app.autosaver.begin(Instant::now());
        let _ = app.update(Message::OpenPath(notes.clone()));
        let _ = app.update(Message::CloseRequested);
        let _ = app.update(Message::Saved(
            0,
            running,
            Err("Save failed: disk full".into()),
        ));
        assert!(app.opening.is_none());
        let later = app.autosaver.begin(Instant::now());
        let _ = app.update(Message::Saved(0, later, Ok(None)));
        assert!(matches!(app.doc, Doc::Scratch));
        // Waiting on a save, then choosing scratch, which the window shows: nothing opens.
        let running = app.autosaver.begin(Instant::now());
        let _ = app.update(Message::OpenPath(notes));
        let _ = app.update(Message::OpenScratch);
        let _ = app.update(Message::Saved(0, running, Ok(None)));
        assert!(matches!(app.doc, Doc::Scratch));
    }

    #[test]
    fn leaving_a_file_whose_last_save_failed_saves_it_again() {
        let (_dir, _paths, mut app, notes) = scratch_window("");
        let _ = app.update(Message::OpenPath(notes.clone()));
        let _ = app.update(Message::Edit(Action::Edit(Edit::Insert('!'))));
        // Two saves of the same text end out of order: the one that failed comes back last,
        // so nothing is pending but the last save failed (and the file on disk lacks the "!").
        let document = app.document;
        let first = app.autosaver.begin(Instant::now());
        let second = app.autosaver.begin(Instant::now());
        let _ = app.update(Message::Saved(document, first, Ok(None)));
        let _ = app.update(Message::Saved(
            document,
            second,
            Err("Save failed: disk full".into()),
        ));
        assert!(!app.autosaver.pending() && !app.autosaver.close_allowed());
        let _ = app.update(Message::OpenScratch);
        assert!(matches!(app.doc, Doc::Scratch));
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "!# notes\r\n");
    }

    /// A window on notes.md with a rewrite started, after `typed` was typed into the original.
    fn rewriting_notes(typed: &str) -> (tempfile::TempDir, Paths, App, PathBuf) {
        let (dir, paths, mut app, notes) = scratch_window("");
        let _ = app.update(Message::OpenPath(notes.clone()));
        for letter in typed.chars() {
            let _ = app.update(Message::Edit(Action::Edit(Edit::Insert(letter))));
        }
        let _ = app.update(Message::ToggleRewrite);
        (dir, paths, app, notes)
    }

    fn type_in(app: &mut App, typed: &str) {
        for letter in typed.chars() {
            let _ = app.update(Message::Edit(Action::Edit(Edit::Insert(letter))));
        }
    }

    #[test]
    fn a_rewrite_saves_to_its_draft_until_ctrl_s() {
        // Typed before the rewrite, inside the autosave pause: that goes to the file first.
        let (_dir, paths, mut app, notes) = rewriting_notes("1");
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "1# notes\r\n");
        type_in(&mut app, "2");
        assert!(app.save_before_leaving());
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "1# notes\r\n");
        let draft = read_draft(&paths.data_dir, &notes);
        assert_eq!(draft.as_deref(), Some("12# notes\n"));
        // What the draft changes is lit, until Ctrl+S writes it over the original (with the file's
        // line endings) and the left shows it.
        let words: Vec<&str> = (app.changes.added.iter())
            .map(|range| &app.pane.model.text()[range.clone()])
            .collect();
        assert_eq!(words, ["2"], "letter by letter");
        assert!(app.rewrite_unsaved());
        let _ = app.update(Message::Save);
        assert_eq!(app.changes, Changes::default());
        assert!(!app.rewrite_unsaved());
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "12# notes\r\n");
        assert_eq!(app.original.as_ref().unwrap().model.text(), "12# notes\n");
        // The original only scrolls and selects.
        let _ = app.update(Message::Original(Action::Edit(Edit::Insert('x'))));
        assert_eq!(app.original.as_ref().unwrap().model.text(), "12# notes\n");
    }

    #[test]
    fn the_menus_undo_and_redo_change_the_text_and_close_the_menu() {
        let (_dir, _paths, mut app, _notes) = scratch_window("");
        type_in(&mut app, "ab");
        app.menu_open = true;
        let _ = app.update(Message::Undo);
        assert!(!app.menu_open);
        assert_eq!(app.pane.model.text(), "");
        app.menu_open = true;
        let _ = app.update(Message::Redo);
        assert!(!app.menu_open);
        assert_eq!(app.pane.model.text(), "ab");
    }

    #[test]
    fn ctrl_z_never_crosses_into_or_out_of_a_rewrite() {
        // An edit before the rewrite: Ctrl+Z in the draft doesn't take it back.
        let (_dir, _paths, mut app, notes) = rewriting_notes("1");
        let _ = app.update(Message::Undo);
        assert_eq!(app.pane.model.text(), "1# notes\n");
        // Typed and taken out again: the draft is the file's text, with history behind it.
        type_in(&mut app, "x");
        let _ = app.update(Message::Undo);
        let _ = app.update(Message::ToggleRewrite);
        let _ = app.update(Message::Redo);
        assert_eq!(app.pane.model.text(), "1# notes\n");
        // Typed and paused: back to the file, and Ctrl+Z doesn't bring the draft into it.
        let _ = app.update(Message::ToggleRewrite);
        type_in(&mut app, "new ");
        let _ = app.update(Message::ToggleRewrite);
        assert!(app.original.is_none());
        assert_eq!(app.pane.model.text(), "1# notes\n");
        assert!(!app.autosaver.pending(), "the file already holds it");
        let _ = app.update(Message::Undo);
        assert_eq!(app.pane.model.text(), "1# notes\n");
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "1# notes\r\n");
    }

    #[test]
    fn pausing_a_rewrite_keeps_its_draft_for_the_next_ctrl_r() {
        let (dir, paths, mut app, notes) = rewriting_notes("");
        type_in(&mut app, "draft ");
        let _ = app.update(Message::ToggleRewrite);
        assert_eq!(
            app.pane.caret(),
            6,
            "the caret stays where it was in the draft"
        );
        assert_eq!(
            read_draft(&paths.data_dir, &notes),
            None,
            "not reopened with the file"
        );
        assert!(app.paused_draft, "the pen shows one waits");
        // Not even after the window moves on and comes back.
        let _ = app.update(Message::OpenPath(dir.path().join("other.txt")));
        assert!(!app.paused_draft, "other.txt has none");
        let _ = app.update(Message::OpenPath(notes.clone()));
        assert!(app.original.is_none());
        assert!(app.paused_draft);
        let _ = app.update(Message::ToggleRewrite);
        assert!(!app.paused_draft);
        assert_eq!(app.pane.model.text(), "draft # notes\n");
        assert_eq!(app.original.as_ref().unwrap().model.text(), "# notes\n");
    }

    #[test]
    fn the_status_bar_counts_the_selection_when_there_is_one() {
        let (_dir, _paths, mut app, _scratch) = scratch_window("");
        type_in(&mut app, "one two three");
        assert_eq!(status_bar::selected_counts(&app), None);
        let _ = app.update(Message::Edit(Action::SelectAll));
        let chosen = status_bar::selected_counts(&app).expect("everything is selected");
        assert_eq!(chosen.words, 3);
        let _ = app.update(Message::Edit(Action::Move(Motion::Left)));
        assert_eq!(
            status_bar::selected_counts(&app),
            None,
            "no selection, no counts"
        );
    }

    #[test]
    fn a_file_reopens_where_it_was_left() {
        let (dir, _paths, mut app, notes) = scratch_window("");
        let long = dir.path().join("long.txt");
        std::fs::write(&long, "one\ntwo\nthree\nfour\n").unwrap();
        let _ = app.update(Message::OpenPath(long.clone()));
        let _ = app.update(Message::Edit(Action::Move(Motion::DocumentEnd)));
        let _ = app.update(Message::Edit(Action::Move(Motion::Up)));
        let _ = app.update(Message::Edit(Action::Move(Motion::Right)));
        let left = app.pane.content.cursor().position;
        assert_eq!((left.line, left.column), (3, 1));
        // Leaving for another file keeps the place, and opening it again goes back there.
        let _ = app.update(Message::OpenPath(notes));
        assert!(app.doc.path().is_some_and(|path| path != long));
        let _ = app.update(Message::OpenPath(long));
        assert_eq!(app.pane.content.cursor().position, left);
    }

    #[test]
    fn ctrl_wheel_zooms_instead_of_scrolling() {
        let (_dir, _paths, mut app, _scratch) = scratch_window("");
        let size = app.settings.font_size;
        let wheel = |y| Message::Scroll(Scroll::Wheel(ScrollDelta::Lines { x: 0.0, y }));
        let _ = app.update(wheel(1.0));
        assert_eq!(app.settings.font_size, size, "a plain wheel scrolls");
        let _ = app.update(Message::Modifiers(keyboard::Modifiers::COMMAND));
        let _ = app.update(wheel(1.0));
        assert_eq!(app.settings.font_size, size + 1.0, "wheel up is bigger");
        let _ = app.update(wheel(-1.0));
        assert_eq!(app.settings.font_size, size);
        // A touchpad's small steps add up to a notch before the size changes.
        let _ = app.update(wheel(0.5));
        assert_eq!(app.settings.font_size, size);
        let _ = app.update(wheel(0.5));
        assert_eq!(app.settings.font_size, size + 1.0);
    }

    #[test]
    fn a_touchpad_scrolls_as_far_as_the_fingers_on_any_screen() {
        let (_dir, _paths, mut app, _scratch) = scratch_window("");
        let swipe = |x, y| Scroll::Wheel(ScrollDelta::Pixels { x, y });
        assert_eq!(app.scroll_pixels(swipe(1.0, -10.0)), Vector::new(0.0, 10.0));
        // Twice the screen pixels for the same way on a screen of scale 2.
        let _ = app.update(Message::Rescaled(2.0));
        assert_eq!(app.scroll_pixels(swipe(0.0, -20.0)), Vector::new(0.0, 10.0));
        // Parts of a screen pixel wait for the rest.
        assert_eq!(app.scroll_pixels(swipe(0.0, -0.6)), Vector::ZERO);
        assert_eq!(app.scroll_pixels(swipe(0.0, -0.6)), Vector::new(0.0, 0.5));
        app.scroll_rest = Vector::ZERO;
        // A notch of the wheel is four rows. Shift turns it sideways only with wrapping off.
        let notch = 4.0 * app.settings.font_size * editor::LINE_HEIGHT;
        let wheel = || Scroll::Wheel(ScrollDelta::Lines { x: 0.0, y: -1.0 });
        let _ = app.update(Message::Modifiers(keyboard::Modifiers::SHIFT));
        assert_eq!(app.scroll_pixels(wheel()), Vector::new(0.0, notch));
        app.settings.word_wrap = false;
        assert_eq!(app.scroll_pixels(wheel()), Vector::new(notch, 0.0));
    }

    #[test]
    fn a_search_that_stops_matching_puts_the_caret_back() {
        let (_dir, _paths, mut app, _scratch) = scratch_window("");
        type_in(&mut app, "a quick fox runs");
        app.pane.put_caret(2);
        let _ = app.update(Message::Find(FindAction::Open));
        let search = |app: &mut App, query: &str| {
            let _ = app.update(Message::Find(FindAction::Query(query.to_string())));
            (app.pane.selection(), app.pane.caret())
        };
        assert_eq!(search(&mut app, "fox"), (Some(8..11), 11));
        assert_eq!(
            search(&mut app, "foxg"),
            (None, 2),
            "no letter is left selected"
        );
        assert_eq!(search(&mut app, "fox"), (Some(8..11), 11));
        // What the user selected since is theirs, and stays.
        app.pane.select(2..7);
        assert_eq!(search(&mut app, "zz"), (Some(2..7), 7));
    }

    #[test]
    fn copy_and_cut_with_nothing_selected_take_the_line() {
        let (_dir, _paths, mut app, _scratch) = scratch_window("");
        type_in(&mut app, "one\ntwo\nthree");
        let paste = |app: &mut App, text: &str| {
            let paste = Edit::Paste(Arc::new(text.to_string()));
            let _ = app.update(Message::Edit(Action::Edit(paste)));
        };
        app.pane.put_caret(5);
        let _ = app.update(Message::Clip { cut: true });
        assert_eq!(app.pane.model.text(), "one\nthree");
        // Pasted from the middle of a line, it goes in above it.
        app.pane.put_caret(6);
        paste(&mut app, "two\n");
        assert_eq!(app.pane.model.text(), "one\ntwo\nthree");
        assert_eq!(app.pane.caret(), 10, "still after the h");
        // Copying some text makes the same words an ordinary paste.
        app.pane.select(0..3);
        let _ = app.update(Message::Clip { cut: false });
        app.pane.put_caret(1);
        paste(&mut app, "two\n");
        assert_eq!(app.pane.model.text(), "otwo\nne\ntwo\nthree");
    }

    #[test]
    fn f3_steps_through_the_matches_with_the_find_bar_closed() {
        let (_dir, _paths, mut app, _scratch) = scratch_window("");
        type_in(&mut app, "ab ab ab");
        let found = |app: &mut App, back: bool| {
            let _ = app.update(Message::Find(FindAction::Next { back }));
            app.pane.selection()
        };
        // Nothing searched yet: F3 opens the bar.
        let _ = app.update(Message::Find(FindAction::Next { back: false }));
        assert!(app.find.open);
        let _ = app.update(Message::Find(FindAction::Query("ab".into())));
        let _ = app.update(Message::CloseMenu);
        assert!(!app.find.open);
        let selected = app.pane.selection();
        // Whichever match the search left selected, F3 goes on to the next, wrapping round.
        assert_eq!(selected, Some(0..2));
        assert_eq!(found(&mut app, false), Some(3..5));
        assert_eq!(found(&mut app, false), Some(6..8));
        assert_eq!(found(&mut app, false), Some(0..2));
        assert_eq!(found(&mut app, true), Some(6..8));
        assert_eq!(found(&mut app, true), Some(3..5));
    }

    #[test]
    fn the_find_bar_looks_again_in_a_draft_picked_up_by_ctrl_r() {
        // The draft is cut down to almost nothing and paused, so the original is much longer.
        let (_dir, _paths, mut app, _notes) = rewriting_notes("");
        let _ = app.update(Message::Edit(Action::SelectAll));
        let _ = app.update(Message::Edit(Action::Edit(Edit::Insert('x'))));
        let _ = app.update(Message::ToggleRewrite);
        assert_eq!(app.pane.model.text(), "# notes\n");
        // Found in the original, near its end; then Ctrl+R shows the one-letter draft.
        let _ = app.update(Message::Find(FindAction::Open));
        let _ = app.update(Message::Find(FindAction::Query("notes".into())));
        assert_eq!(app.find.matches.first(), Some(&(2..7)));
        let _ = app.update(Message::ToggleRewrite);
        assert_eq!(app.pane.model.text(), "x");
        // Both used to panic on the stale match, the drawing on every frame.
        assert!(app.find.matches.is_empty());
        assert!(app.find_runs().is_empty());
        let _ = app.update(Message::EnterKey { shift: false });
    }

    #[test]
    fn lit_changes_follow_the_typing_until_the_comparison_answers() {
        let (_dir, _paths, mut app, _notes) = rewriting_notes("");
        type_in(&mut app, "x");
        // The comparison runs off the UI thread; its answer counts only for the text it saw.
        let current = app.diff_generation;
        let found = Changes {
            removed: vec![],
            added: vec![3..4, 6..7],
        };
        let _ = app.update(Message::Changed(current, found.clone()));
        assert_eq!(app.changes, found);
        let stale = Changes {
            removed: vec![0..1, 2..3],
            added: vec![],
        };
        let _ = app.update(Message::Changed(current - 1, stale));
        assert_eq!(app.changes, found, "an answer to an older text is dropped");
        // Typing moves what's lit along and lights itself, until the next answer.
        let _ = app.update(Message::Edit(Action::Move(Motion::DocumentStart)));
        type_in(&mut app, "ab");
        assert_eq!(app.changes.added, [0..2, 5..6, 8..9]);
        assert!(
            app.diff_generation > current,
            "the running comparison is of older text"
        );
    }

    #[test]
    fn reset_puts_the_draft_back_to_the_file_as_one_undo_step() {
        let (_dir, _paths, mut app, _notes) = rewriting_notes("");
        type_in(&mut app, "draft ");
        let _ = app.update(Message::Edit(Action::Move(Motion::DocumentStart)));
        let _ = app.update(Message::ResetRewrite);
        assert_eq!(app.pane.model.text(), "# notes\n");
        assert!(app.original.is_some(), "the split stays");
        assert_eq!(app.pane.caret(), 0, "the caret stays where it was");
        let _ = app.update(Message::Undo);
        assert_eq!(app.pane.model.text(), "draft # notes\n");
        let shift = keyboard::Modifiers::COMMAND | keyboard::Modifiers::SHIFT;
        let press = shortcut_for("r", "R", shift);
        assert!(matches!(press, Some(Message::ResetRewrite)));
    }

    #[test]
    fn a_rewrite_left_open_comes_back_with_its_document() {
        let (_dir, paths, mut app, notes) = rewriting_notes("");
        type_in(&mut app, "draft ");
        let _ = app.update(Message::OpenScratch);
        assert!(app.original.is_none());
        let _ = app.update(Message::OpenPath(notes.clone()));
        assert_eq!(app.pane.model.text(), "draft # notes\n");
        assert_eq!(app.original.as_ref().unwrap().model.text(), "# notes\n");
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "# notes\r\n");
        // Another window can't edit it, so it shows the file and leaves the draft alone; its
        // Ctrl+R says why it does nothing.
        let (mut other, _) = App::with_paths(file_doc(&notes), paths.clone());
        assert!(other.original.is_none());
        let _ = other.update(Message::ToggleRewrite);
        assert!(other.original.is_none());
        assert!(other.notice.is_some());
        assert!(read_draft(&paths.data_dir, &notes).is_some());
    }

    #[test]
    fn save_as_ends_a_rewrite_with_the_draft_in_the_new_file() {
        let (dir, paths, mut app, notes) = rewriting_notes("");
        type_in(&mut app, "draft ");
        let copy = dir.path().join("copy.md");
        let _ = app.update(Message::SaveAsPicked(app.document, copy.clone()));
        assert!(app.original.is_none());
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "draft # notes\r\n");
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "# notes\r\n");
        assert_eq!(read_draft(&paths.data_dir, &notes), None);
    }

    #[test]
    fn a_draft_whose_file_changed_elsewhere_waits_for_a_second_ctrl_s() {
        let (_dir, _paths, mut app, notes) = rewriting_notes("");
        type_in(&mut app, "draft ");
        let _ = app.update(Message::OpenScratch);
        // Another program writes the file while the draft is closed.
        std::fs::write(&notes, "# notes, edited elsewhere\n").unwrap();
        let _ = app.update(Message::OpenPath(notes.clone()));
        assert!(app.original.is_some());
        assert!(app.stale_draft.is_some(), "said so in the status bar");
        let _ = app.update(Message::Save);
        assert_eq!(
            std::fs::read_to_string(&notes).unwrap(),
            "# notes, edited elsewhere\n",
            "the first Ctrl+S is refused"
        );
        let _ = app.update(Message::Save);
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "draft # notes\n");
        assert!(app.stale_draft.is_none());
        // Paused and picked up again with the file unchanged since: nothing to say.
        type_in(&mut app, "more ");
        let _ = app.update(Message::ToggleRewrite);
        let _ = app.update(Message::ToggleRewrite);
        assert!(app.stale_draft.is_none());
    }

    #[test]
    fn a_rewrite_counts_its_original_for_the_status_bar() {
        let (_dir, _paths, mut app, _notes) = rewriting_notes("");
        assert_eq!(app.original_counts, None, "counted off the UI thread");
        let counts = Counts::of("# notes\n");
        let _ = app.update(Message::OriginalCounted(
            app.document - 1,
            Counts::of("old"),
        ));
        assert_eq!(
            app.original_counts, None,
            "an answer for another document is dropped"
        );
        let _ = app.update(Message::OriginalCounted(app.document, counts));
        assert_eq!(app.original_counts, Some(counts));
        // Ctrl+S changes the original, so it is counted again.
        type_in(&mut app, "more ");
        let _ = app.update(Message::Save);
        assert_eq!(app.original_counts, None);
    }

    #[test]
    fn a_rewrite_started_over_a_suggestion_keeps_the_caret_in_the_text() {
        let (_dir, _paths, mut app, notes) = scratch_window("");
        let _ = app.update(Message::OpenPath(notes.clone()));
        type_in(&mut app, "cold tea");
        // Suggesting "hot" for "cold" shows "cold" struck out and "hot" added after it, so the
        // widget's line is longer than the document's; put the caret at its end.
        app.pane.suggest(0..4, "hot").unwrap();
        let _ = app.update(Message::Edit(Action::Move(Motion::End)));
        let _ = app.update(Message::ToggleRewrite);
        assert!(app.original.is_some());
        let text = app.pane.model.text().to_string();
        assert!(app.pane.caret() <= text.len());
        // Used to crash in the text layout, the caret being past the end of the line.
        let _ = app.update(Message::Indent);
        assert_eq!(app.pane.model.text(), "cold tea# notes    \n");
    }

    #[test]
    fn ctrl_r_toggles_a_rewrite_but_not_in_scratch() {
        let press = shortcut_for("r", "r", keyboard::Modifiers::COMMAND);
        assert!(matches!(press, Some(Message::ToggleRewrite)));
        let (_dir, _paths, mut app, _notes) = scratch_window("jotted");
        let _ = app.update(Message::ToggleRewrite);
        assert!(app.original.is_none());
        assert!(!app.can_rewrite());
        assert!(app.notice.is_some(), "the status bar says why");
    }

    #[test]
    fn a_file_that_cant_be_opened_leaves_scratch_as_it_was() {
        let (dir, _paths, mut app, _notes) = scratch_window("mine");
        let binary = dir.path().join("binary.txt");
        std::fs::write(&binary, [0x7f, 0x00, 0xff]).unwrap();
        let _ = app.update(Message::OpenPath(binary));
        assert!(matches!(app.doc, Doc::Scratch));
        assert_eq!(app.pane.model.text(), "mine");
        let notice = app.notice.as_ref().map(|(words, _)| words.as_str());
        assert_eq!(notice, Some("Couldn't open: binary file, not text"));
    }

    #[test]
    fn a_file_that_isnt_utf8_opens_here_read_only() {
        let (dir, _paths, mut app, _notes) = scratch_window("mine");
        let latin1 = dir.path().join("latin1.txt");
        std::fs::write(&latin1, b"caf\xe9").unwrap();
        let _ = app.update(Message::OpenPath(latin1.clone()));
        assert!(matches!(app.doc, Doc::File { .. }));
        assert_eq!(app.pane.model.text(), "caf\u{fffd}");
        assert!(!app.editable());
        assert_eq!(std::fs::read(&latin1).unwrap(), b"caf\xe9");
    }
}
