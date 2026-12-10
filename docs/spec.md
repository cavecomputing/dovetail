# Dovetail: implementation spec

A native desktop text editor, written in Rust, for Linux first; it also builds and runs on macOS and Windows (2026-10-18). By default it's a fast, minimal plain-text editor and scratchpad. On top of that, it has a project mode for iterating on prompts and other writing across versions. That mode keeps track of which ideas from the old version made it into the new one, and how much space each one takes.

- Mockups (drawn under the old working name Word Designer, on the `rewrite` branch in `docs/mockups/`): the boards are plain doc, writing view, Claude pane, idea weights, commit check and settings; the settings board is superseded by §10's layout like `settings.toml` (2026-10-18). They're drawn in HTML only to show the native UI.
- Name: **Dovetail** (2026-10-17). It replaces the working name Word Designer.

> **What `main` builds (2026-10-18):** for now `main` is the plain editor and scratchpad (§2 to §6, §10, §11) plus the assistant pane (§9) without its project parts. Project mode (the Rewrite flow, project format and commit check in §7, and ideas, paint and weights in §8, plus the project parts of the other sections) lives on the `rewrite` branch until the basic text editing is solid. This spec keeps the whole design; the notes below mark what is only on `rewrite`.

---

## 1. The problem it solves

Rewriting a prompt usually means two windows side by side: the old version on the left, and a line-by-line rewrite on the right. Then come several passes to condense it. The hard part is remembering which phrases and ideas map between versions. The biggest fear is that an idea's feeling or weight gets quietly written out without anyone noticing.

## 2. Look and feel

- **Vibe:** programmer-esque, like a simpler VS Code. Calm and minimal, the way Typora is.
- **Native desktop app**, not a web app. The content fills the window edge to edge, with no framed card or gap around it.
- **No branding** in the app: no logo or wordmark.
- **Colours:** the cavecomputing design system's Gruvbox palette, in dark (default) and light.
  - Roles: `bg-surface` for the window, `bg-page` for the status bar, `bg-raised` for cards and chips, `fg` and `fg-muted` for text. Yellow `accent-text` for focus and active items, aqua for success, orange `accent-warm` for warnings. No red, except the see-through red behind text a suggested edit takes out.
- **Font:** JetBrains Mono Nerd Font everywhere, in both the UI and the editor, in its NL build without ligatures (2026-10-18: ligatures like `</` looked cramped). Default size 14. This deliberately overrides the design system's system-fonts rule. The Nerd Font glyphs can double as the app's icons.
- **Top strip:** about 32px tall, no border, same colour as the page. It holds **only the window controls**, which are plain glyphs, not GNOME circles. GTK-style big header bars are out.
  - Auto-sense: hide the app-drawn controls under a tiling WM. On Hyprland, check `HYPRLAND_INSTANCE_SIGNATURE` and/or the Wayland decoration support. Show them everywhere else, since not every machine is tiling. Can be overridden in Settings.
  - Per OS (2026-10-18): on Linux and Windows the window is undecorated, so the strip holds the app's glyph controls and the window's edges, top included, resize it. Windows adds a drop shadow, and rounded corners on Windows 11. On GNOME (2026-12-06; Mutter gives an undecorated window square corners) the window is transparent and the page draws its own rounded corners and a 1px edge, square again while maximized or fullscreen; other desktops are unchanged. Without a GPU the software renderer cannot do transparency, so the corners show black there. On macOS the window keeps the system's see-through, untitled title bar: its traffic lights sit in the strip, macOS resizes the window, and the strip is always there with nothing of ours in it, so Settings has no Window row there.
- **Status bar** at the bottom, VS Code style, 29px, mono 11px. See §6.

## 3. Opening behaviour

| Action | Result |
|---|---|
| Launch the app | Opens the one continuous **scratch space**, resuming exactly where it was left (text, cursor, scroll). |
| Open a project file (`.dovetail`) | Opens that project (`rewrite` branch only). |
| Open a `.txt`, `.md`, `.markdown`, a config file (`.json`, `.yaml`, `.yml`, `.toml`, `.ini`, `.cfg`, `.conf`) or a shell script (`.sh`, `.bash`, or no extension and a `#!` line naming sh, bash or dash) | Opens just that text file. A name with no file yet opens empty, and the file is created by its first save (2026-11-13: creating it on open left empty files and folders behind every mistyped path). Markdown and config files are coloured (§5), never rendered. New file and Save as keep a typed name as it is, any extension included (2026-10-18). |

- **No tabs, one window per launch.** Each launch (from the app menu, the terminal or a file manager) is its own window, which plays well with tiling WMs. Opening from inside the app (`Ctrl+O`, `Ctrl+P`, Recent in the menu, `Ctrl+0` for scratch) replaces the document in the same window instead (2026-10-18: separate windows had become more annoying than useful). The document being left is saved first (scratch with its cursor); if that save fails, or the new document can't be opened (open in another window, or a binary file), the window stays as it was and the status bar says why. A file whose save was refused because it changed on disk isn't left until Reload or Keep mine is chosen. Opening the document already shown does nothing. Scratch resumes where it was left, here or in the next window that opens it.
- `Ctrl+P` opens a quick switcher with fuzzy search over recent files (and projects, on the `rewrite` branch). Scratch is always its first row, whatever is typed, and the rows are numbered 0 (scratch) to 9 (2026-10-18): with nothing typed, a row's number opens it, and `Ctrl+number` does at any time. `Ctrl+P` then Enter still opens the most recent file, which is highlighted first. The last 50 files opened are kept (2026-11-13; ten before): the newest eleven are listed, and typing finds any of them by name, or by the folder's letters when the name alone doesn't match.
- `Ctrl+Shift+P` opens a command palette that looks like the switcher and lists only the tools for the kind of file open (2026-10-18): Format JSON and Minify JSON in a `.json` file, New Host block in an SSH config (2026-10-25), and a line saying there are none elsewhere. Typing filters them, Enter runs the highlighted one.
- The `Ctrl+O` picker, the `Ctrl+P` switcher and the `Ctrl+Shift+P` palette are drawn like the assistant pane (2026-10-19): in a raised panel near the top, a `>` prompt with no box (no line above it saying what the panel is: it read as busy), plain rows in one 13px mono size (the highlighted one in `accent-text` on a band, folders `accent-cool` with a `/`, the switcher's numbers and folders `fg-subtle`), and a `#` line of keys at the end. No icons.
- `Ctrl+O` is the app's own picker, not the system dialog (2026-10-19, kept when folders were dropped): a path box starting at the open file's folder, the folder's entries below, filtered by the name typed after the last `/`. Enter, Tab, → or a click goes into the highlighted folder, and Enter or a click opens the highlighted file in the window. ← goes up to the folder above, highlighting the one left, and with nothing typed after the `/` the first row is `../`, the folder above (2026-10-19).
- **Files on SSH hosts** (2026-11-13). A host and a colon at the start of the picker's box, `alias:path`, names a folder on that host, as rclone writes a remote; without a colon the box names a folder on this computer, and the rows offer no hosts (2026-11-13: the first version put an `ssh:` row listing the SSH config's hosts at the top of every folder, which made the picker more than this computer's folders). `alias:` is the home folder there, a path after the colon is from the home folder unless it starts at `/`, and once the folder has come the box holds its whole path, `alias:/path/`; from there its folders work like local ones. A file's whole name and Enter opens it without waiting for its folder's rows. The host is whatever `ssh` takes: an alias from `~/.ssh/config`, or `user@host`. A local name with a colon is reached through its folder (`~/a:b`, `./a:b`), and on Windows one letter and a colon is a drive. A file there is named `alias:/path` in the status bar, the switcher and the recent list. The app drives the system's `ssh` (no SSH library: the user's config, agent, jump hosts and known hosts then all apply, and nothing new is trusted with keys), with `BatchMode` so it never prompts: keys or the agent only. Each operation is one run of a fixed `sh` script on the host, with paths sent on its input, never in the command line. On Linux the runs share one connection (2026-11-13): ssh's own `ControlMaster`, its socket in `$XDG_RUNTIME_DIR/<config dir>/`, closed two minutes after its last use, so only the first request to a host pays for the connect and login. A host whose config already names a `ControlPath` (asked with `ssh -G`) is left to it, since that connection may be one logged in to by hand. A run given up on for silence deletes the sockets, so the next connects afresh. Not on macOS (no private folder with a path short enough for a socket) or Windows (its ssh can't share). A folder or file is fetched off the UI thread, and the window stays on its document until the file has arrived. Limits: a Unix-like host with `sh` and `cksum`; files up to 32 MB; no create, rename, delete or Save as on a host; Rewrite (§7) is for local files. Saving is in §4.
- No folders (2026-10-19): a folder pane was built and then dropped; the app opens files only, and the recent list holds only files.
- `Ctrl+0` (or similar) jumps back to scratch from anywhere, in the same window.
- `Ctrl+,` opens and closes Settings, a panel over the window (2026-10-18: not a separate window). See §10.
- `Ctrl+L` opens and closes the assistant pane.
- The usual editor keys too (2026-10-18): `Ctrl+N` new window (2026-12-10: it first asked where to save a new file, which got in the way of jotting a note or opening several files; now it starts another window process on an empty untitled file, with nothing asked, and this window is left alone. The file is `untitled-N.txt` in the data folder, so autosave, undo and the lock work as for any file and typed text is never lost; the window reads Untitled N, `Ctrl+S` and Save as ask where to save it and then delete the untitled file, and closing the window with nothing typed deletes it. Text that was typed stays, reachable from Recent. There is no save prompt), `Ctrl+O` open, `Ctrl+S` save (see §4), `Ctrl+Shift+S` save as (in scratch, save the selection, see §4), `Ctrl+W` close the window, `Ctrl+F` find, `Ctrl+=` / `Ctrl+-` font size.
- On macOS each `Ctrl` shortcut is `⌘` instead, and the menu and hints write shortcuts the macOS way (`⇧⌘S`). macOS also gets its usual `⌘↑` / `⌘↓` (start and end of the text), `⌘M` (minimize) and `⌘G` / `⇧⌘G` (next and previous match). `⌘Q` closes the window, so it waits for the save like any close (§4).
- **Find** (`Ctrl+F`): a bar just above the status bar. Matches ignore case (unless Match case is on; Whole word is the other switch) and are lit up in the text, the current one outlined; Enter and Shift+Enter step through them, Esc closes the bar and leaves the match selected. On the `rewrite` branch, in a project it searches the draft.
- **Find and replace** (`Ctrl+Shift+F` everywhere, 2026-10-18; `⇧⌘F` on macOS): the find bar with a Replace box under it. Enter in it replaces the selected match and moves to the next, Ctrl+Enter replaces every match as one undo step.
- **Go to line** (`Ctrl+G`; `⌃G` on macOS, where `⌘G` is the next match): a box in the find bar's place; the caret jumps to the typed line as it's typed, Enter goes back to the text.
- Startup has to be near-instant: launch, jot, close. This is a key reason to prefer pure Rust over a webview.
- Launch from the app menu or a short terminal command.
- Install for the current user from a checkout, one script per OS (2026-10-18). On Linux it registers a `.desktop` app that can open `.txt`, Markdown and config files (the `rewrite` branch also registers a MIME type for `.dovetail`). On Windows it adds a Start Menu entry and an "Open with" entry for `.txt`, Markdown and config files. On macOS it makes an app bundle in `~/Applications` that registers no file types: Finder hands a file to an app in an Apple Event, which winit 0.30 can't receive, so for now files open from the terminal command or from inside the app.

## 4. Saving

- **Everything autosaves**, scratch included. There's never a "save changes?" prompt.
- `Ctrl+S` still does something useful (2026-10-18). In a `.txt` (or a project, on the `rewrite` branch) it writes now instead of after the pause. Scratch has no file, so there it asks where to save: the window becomes that `.txt`, and scratch is cleared with the emptying as an undo step, so the next scratch window's Ctrl+Z brings the text back (as after a Rewrite, on the `rewrite` branch).
- In scratch, `Ctrl+Shift+S` (Save selection as, also in the menu; 2026-11-13) saves only the selected text to a new file and takes it out of scratch as one undo step, for notes that became their own thing. The window then opens the new file, as `Ctrl+O` would (2026-11-13: it first stayed on scratch, but the notes just split off are what comes next); `Ctrl+0` goes back to scratch, where `Ctrl+Z` brings the text back. The text leaves scratch only once the file is written. With nothing selected it says so in the status bar instead of saving all of scratch, which would empty it. Not offered while scratch is read-only.
- `Ctrl+Shift+S` (Save as) moves a `.txt` to a new file and keeps editing there; the old file keeps its last save. On the `rewrite` branch, projects live in their own folder, so they have no Save as.
- **A file changed on disk by something else** is never saved over: the save is refused, and the status bar offers Reload or Keep mine. When the window gets the keyboard back with nothing unsaved in it, the file is read again by itself, as one undo step, with a notice (2026-11-13; before, a window never reloaded by itself and only its next save noticed). A file on a host is not asked about on focus.
- **Closing waits for the save.** The window only closes once the latest autosave has been written. If a save fails, the window stays open and says why. Logging out, shutting down or restarting the computer (Windows Update's restarts too), Quit from the Dock on macOS, and the app being killed or losing its display don't close the window first, so the text autosave hasn't written yet is written then, as the app goes (`core/shutdown.rs`).
- **A file on an SSH host** (§3; 2026-11-13) is saved so that neither a dropped connection nor a second writer can cost text. The whole text goes to a hidden temp file beside the target (a copy of the old file, so permissions carry over). The script on the host checks the temp file's `cksum` against the one sent with it (a cut upload looks like a short file otherwise), then that the target is still a file this window has seen (the one it read or last saved, or any save it sent whose answer never came back), and only then renames the temp file over it. So the host holds the old file or the new one; a file changed there gets Reload or Keep mine, as on disk; and a save that arrived with its answer lost is recognised at the next one. Before each save the text and its undo steps are written to the data folder (`remote/`), and deleted when the host confirms: text that never arrived (host away, app killed, shutdown) comes back, undo steps included, when the file is next opened, and the next launch names it in the status bar. A failed save is tried again every five seconds. Closing or leaving the file sends it first; if the host doesn't take it the window stays and says so once, and the second try leaves with the text kept locally, so a host that is away never holds a window open.
- The scratch space persists between launches as a single document.
- Plain docs are ordinary `.txt` files, or Markdown `.md` files, saved exactly the same way.

## 5. Plain editor (the default)

- Text starts at the top left, like any text editor, with only a small margin (2026-10-18: a centred, floating column didn't feel like an editor). Word wrap is on by default.
- Reading mode is either **Full width** (the default) or **Comfort**, which caps lines at a number of characters (80 by default, adjustable), still anchored left.
- Optional line numbers left of the text, like vim's `set number` (2026-10-18), off by default. Ctrl+Shift+L (⇧⌘L on macOS) turns them on and off; it changes the setting, so every window follows and it's remembered. Each line's number is right-aligned against the text, in the text's font and size and on its baseline, and a wrapped line has a number only on its first row. Numbers are in `fg-subtle` and the caret's line in `fg`, with a two-character gap and no divider, as in vim (2026-10-18: a full-height divider read as a table border, and a yellow number vied with headings). The gutter is as wide as the largest number needs plus a gap, and widens the column rather than narrowing the text, so Comfort still holds its number of characters. Clicking in it puts the cursor at the start of that row.
- A scroll bar at the editor's right edge, the same rail and handle as Settings' (2026-10-18), shown only when the text is taller than the view. Dragging the handle or pressing the rail scrolls the text. cosmic-text lays out only lines it has shown, so until then a long wrapped line counts as one row and the handle's size is close rather than exact. The view scrolls on past the end of a text taller than it, until the last line is halfway up the editor (2026-11-13), so the end of a long text isn't typed on the bottom edge.
- The Tab key inserts **4 spaces** by default (configurable) and never writes a tab character; with several lines selected it indents each of them.
- The editing keys do the convenient thing, as in a code editor (2026-10-18). Enter starts the new line indented like the one the cursor is on, as far as the cursor; on a line of only spaces the spaces go down with the cursor, so none are left trailing. Backspace in the spaces at the start of a line deletes back to the previous indent stop, so one press takes back a Tab. Ctrl+Backspace and Ctrl+Delete delete the word before or after the cursor (⌥⌫ and ⌥⌦ on macOS, where ⌘⌫ and ⌘⌦ delete to the start and end of the line). Alt+↑ and Alt+↓ (⌥↑ and ⌥↓ on macOS) move the line, or every selected line, up or down. Ctrl+Shift+D duplicates them below and Ctrl+Shift+K deletes them. Ctrl+D selects the word at the caret, then each next place it appears as well (matching case, whole words for a word), and typing changes them all at once, as in VS Code; moving the caret or Esc lets them go.
- In shell scripts and JSON files typing helps with blocks (2026-10-18). Brackets and quotes close themselves (scripts `( [ { " '` and the backtick, JSON `[ { "`): before a space, a closer or the end of the line the pair goes in with the caret between, around a selection it wraps it, and typing a closer right before the same one steps over it; a quote after a letter, digit or backslash, and an opener before a word, are typed alone. Backspace in an empty pair deletes both. Enter indents a step after a line that opens a block (`{ [ (`, and in scripts `then`, `do`, `else`, `case … in`, a `pattern)`), a step less after a script's `;;`, and between a bracket pair puts the closer on its own line. A line that ends a block (`} ] )`, and `fi`, `done`, `esac`, `else`, `elif`) is lined up with its block's start when Enter is pressed on it. Shift+Enter stays the plain new line. The same helpers work inside a Markdown fence that names `json`, `yaml`/`yml`, or `sh`/`bash`/`shell`, on the lines between the fences (2026-10-30); YAML there steps by 2 spaces.
- In YAML files indenting follows the file (2026-10-18): Tab, Shift+Tab, Backspace and Enter use the file's smallest indent as their step (2 when nothing is indented yet) instead of the `tab_spaces` setting, whose comment in Settings says so. Enter indents a step after `key:`, a block scalar (`key: |`, `>-`, ...) or a bare `-`, and after `- key: value` lines the next line up with the key.
- Ctrl+/ (⌘/ on macOS) comments out the caret's line, or every line the selection is on, in a shell script or a YAML, TOML or INI file (2026-10-18): `# ` goes in at the smallest indent among them, so the block keeps its shape, and blank lines are left alone. When every one is already a comment, the `#` (and a space after it) comes off instead. One undo step, and the selection stays on the same text. JSON, Markdown and plain text have no comments, so it does nothing there.
- Optional colouring for XML tags and `{{macros}}`. This matters for prompts that use `<system_instructions status="enabled">`, `{{char}}`, `{{user}}` and `{{#x}}…{{/x}}` blocks. Plain prose has to work just as well.
- Markdown files (`.md` and `.markdown`, 2026-10-18) are coloured as they're typed: `#` headings in the accent and bold, list bullets, numbers and task boxes, quotes muted, fenced code and `code spans` in aqua, bold and italic in the bundled bold and italic faces, `~~struck~~` text subtle, and links with their text in the cool accent and the `(url)` subtle. The markers stay visible and the text stays exactly as typed. `.txt` files stay plain; scratch follows Markdown's rules unless the `scratch_syntax` setting says `plain` (2026-10-20; Markdown the default, 2026-10-22).
- In Markdown files the keys know about lists (2026-10-18). Enter on a list item starts the next one with the same indentation and quote markers, the same bullet or the next number (later numbers aren't renumbered), and an empty `[ ]` task box if the item had one; on a `>` quote line it continues the quote. Enter on an empty item ends the list instead: an indented item unindents a step, any other loses its marker, and a quote line with nothing else loses its `>`. Enter at the end of a fence that opens a code block nothing below closes puts the closing fence (the same characters and length, with the line's indent and `>` markers) two lines down, with the cursor on the empty line between (2026-10-18). With the cursor in the line's marker, or in fenced code, Enter is the plain one above, and Shift+Enter always is. Tab on a list item nests it: the whole line moves in a step, wherever the cursor is on it, and Shift+Tab moves it back out. Ctrl+B and Ctrl+I (⌘B and ⌘I on macOS) put `**` or `_` (GitHub's italic, so it never runs into `**`; `*` against a letter or digit, where Markdown reads `_` as part of the word) around the selection and keep it selected, or with nothing selected put in a pair with the cursor between; when the markers are already there they come off. Ctrl+Shift+Enter (⇧⌘↩ on macOS; 2026-10-22) ticks the task boxes on the caret's line or every selected line (`[ ]` to `[x]`), or unticks them when they all are ticked; a line without a box gets an empty one first (a list item after its marker, any other line a `- [ ]`), so plain lines become a task list in one press and are ticked with the next. Headings, rules, blank lines and fenced code are left alone. One undo step, and the selection stays on the same text.
- There's no markdown rendering. It isn't needed.
- JSON files (`.json`, 2026-10-18) are coloured as they're typed: keys `accent-cool`, strings `accent-aqua`, numbers `accent-text`, `true`/`false`/`null` `accent-warm`, with tags and macros still coloured inside strings. After the same pause as the token count, the text is checked in the background; invalid JSON puts the first problem, with its line and column, in the status bar in orange. The command palette (`Ctrl+Shift+P`, 2026-10-18) has Format JSON (one value per line, indented by the Tab setting) and Minify JSON (one line); they are not in the menu. Both only change the whitespace between values, so key order and number digits are kept, are one undo step, and refuse invalid JSON with a notice beside the problem.
- Config files are coloured and checked the same way (2026-10-18): YAML (`.yaml`, `.yml`), TOML (`.toml`) and INI (`.ini`, `.cfg`, `.conf`; also `.desktop` files, systemd units and `.gitconfig`, `.gitmodules`, `.editorconfig`, `.npmrc` and `.env`, which are INI in all but name; 2026-10-22). The same roles as JSON, plus comments and YAML's markers (`---`, `-`, `|`, anchors, tags) in `fg-subtle`, and INI sections and TOML tables in `accent-text` bold. A YAML block scalar's lines and a TOML multi-line string are coloured as text. YAML is checked with saphyr-parser, TOML with the `toml` crate; INI, which has no one standard, only needs each line to be a section, a key and value, a comment, blank, or an indented carry-on of a value (as Python's configparser reads it). No Format for these, since rewriting would lose comments.
- SSH config files (2026-10-25) are known by their folders, since none has an extension: `config` in a `.ssh` folder, anything in `.ssh/config.d/`, and `ssh_config`, `sshd_config` and their `.d` files in an `ssh` folder (`/etc/ssh`). Folder names, not whole paths, so one test serves every OS. `Host` and `Match` are sections (`accent-text` bold), other keywords `accent-cool`, numbers `accent-text`, `yes`/`no`/`ask`/`accept-new` and ssh's other fixed words `accent-warm`, other values `accent-aqua`, `#` comments `fg-subtle`. The check asks for a keyword OpenSSH knows (one list for ssh_config and sshd_config, 2026-10-25) with a value on every line, and closed quotes. The palette has New Host block: a `Host` block (`HostName`, `User` from the OS login, `Port 22`, `IdentityFile ~/.ssh/id_ed25519`, indented by the Tab setting) after the caret's line, one blank line either side, with the placeholder name selected. Tab at the end of a line's first word completes the keyword from the same list (2026-10-25): one match or an exact one gives the keyword, its spelling and a space; several give what they share; none, or anywhere else, Tab indents.
- Shell scripts (2026-10-18): `.sh` and `.bash` files, bash's own dotfiles (`.bashrc`, `.bash_profile`, `.bash_aliases`, `.bash_logout`), `.profile`, `.xinitrc`, `.xprofile` and `PKGBUILD` (2026-10-22; zsh's files stay plain, since `bash -n` can't check them), and a file with no extension whose `#!` line runs sh, bash or dash (directly or through `env`). Keywords where a command could start in `accent-warm`, `$variables` and `${…}` (inside `"…"` strings and unquoted here-documents too), assignments and function names in `accent-cool`, strings in `accent-aqua`, comments and here-document markers in `fg-subtle`. Strings and here-documents carry on over lines. After the usual pause the script is checked with `bash -n` (it parses without running), and its first error goes in the status bar like a data file's; no check when bash isn't installed, nor on Windows, where `bash` is usually WSL's and slow to start.

## 6. Status bar

Left to right:

- **Plain doc (`main`):** `☰ menu` · save dot · path (or `Scratch`) … words · tokens · assistant toggle
- **Plain doc (`rewrite` branch):** the same, then the **pen icon (Rewrite)**
- **Project (`rewrite` branch):** `☰ menu` · save dot · project path · `v3 → draft` … words · tokens · `−45% vs v3` · assistant toggle · **Commit**

Rules:
- On the `rewrite` branch the bottom-right corner always holds the **next step**: the pen icon on plain docs, Commit in projects. On `main` it holds the assistant toggle.
- **Save dot:** green means saved (quiet, with the word on hover). Yellow with a gentle pulse means saving. Orange with words means the save failed, for example "Save failed: disk full", and also blocks closing. There's no "unsaved" state, because everything autosaves.
- What the token count is (an estimate, four bytes a token) and the encoding show on hover over it, not in the bar. Line and column are off by default and can be turned on.
- Right-clicking the text opens a context menu at the pointer (2026-11-26), drawn like the menu above and moved in to fit the window: cut, copy, paste, select all; undo, redo; find, duplicate lines, delete lines, comment lines (files with a comment marker), bold and italic (Markdown), the palette's tools (Format JSON, New Host block) and save selection as (scratch). A row that can't apply right now is greyed out (cut and copy with nothing selected, undo and redo with nothing to undo, everything that changes text in a read-only window); a row for another kind of file is left out. A right click with a selection keeps it; without one it moves the caret to the click first. Esc or a click anywhere else closes it. Not on a rewrite's original.
- The menu holds new window, open, open recent, save as (in scratch, save to a file and save selection as), find, replace, go to line, show or hide line numbers, settings and scratch. A list of the six most recent files was at the bottom (2026-10-18; six, 2026-10-19) and was taken out (2026-11-14): `open recent` and `Ctrl+P` reach them. It is drawn like the `Ctrl+P` switcher (2026-10-19): lowercase words in the 13px mono size, shortcuts dimmed on the right, no rounded rows. File-type tools (Format and Minify JSON) are in the `Ctrl+Shift+P` palette instead (2026-10-18). On the `rewrite` branch a project's menu adds version history and idea weights.

## 7. Split review: the first step of rewriting

The `rewrite` branch below is set aside; its features come back one step at a time (2026-10-23).
The first step is a split review, in any file (not scratch, 2026-10-24): `Ctrl+R` (2026-10-23, so `Ctrl+Shift+S`
stays Save as), the pen in the status bar beside the assistant toggle, or "rewrite" in the menu.

- The window splits: the original on the left, read-only, and an editable copy on the right.
  The original is set apart by look alone, no label (2026-10-24): it sits on `bg-page` in dark
  and `bg-raised` in light (where `bg-page` is paler than the window; 2026-10-24), its text
  in `fg` at 80% and its syntax colours faded to 80%, not dropped (2026-10-24: without them it was hard to
  match a place on the left to the same place on the right). A read-only file's colours fade the
  same way. Neither shows a caret, nor lights the caret's line number, so nothing suggests typing
  there; selecting and copying stay (2026-10-24).
- The status bar's counts show the original's, then the draft's: `108 → 120 words · ~158 →
  ~170 tokens` (2026-10-24). The original is counted off the UI thread when the split opens and
  after each `Ctrl+S`.
- The copy autosaves to a draft file in the data folder (`drafts/`, named like the document's lock),
  never to the original. `Ctrl+S` writes it over the original and the left side shows the result;
  the split stays.
- `Ctrl+R` again (the pen, the menu) pauses the rewrite (2026-10-24): back to the original as
  last saved, the draft moved aside (`.paused`) for the next `Ctrl+R`, and not reopened with the
  file. A draft no different from the original isn't kept. While a paused draft waits, the pen
  is lit at half strength and it and the menu say "resume rewrite" (2026-10-24). Reset rewrite (`Ctrl+Shift+R`, the
  menu) puts the draft back to the original's text as one undo step, the split staying. Undo never crosses the rewrite's
  edges (2026-10-24): the draft starts its own history, and the original comes back with its own,
  so `Ctrl+Z` can't put the draft's changes into the file.
- What the draft changes from the original is lit as it's typed (2026-10-24), letter by letter
  within a word (a word swapped for another lights whole, not around a letter or two they
  share, and a line with more than half its letters changed lights whole, each side judged on
  its own, 2026-10-24) and faintly (`added` behind text put in on the right, `removed` behind text taken out on the left;
  no strike-through), so it doesn't pull the eye from the text. The save dot stays steady yellow
  while the draft differs from the file; `Ctrl+S` clears the lit changes and the dot goes aqua.
- A draft left by a closed window, or a crash, brings the split back the next time its document
  opens in a window that can edit it.
- A fingerprint of the original the draft started from, and the file's path, sit beside the
  draft (`.base`, written at the start and on each `Ctrl+S`). If the file changed elsewhere while
  the draft was closed or paused, a lasting orange warning sits where syntax problems show, and
  the first `Ctrl+S` is refused; a second writes (2026-10-24).

## 7a. Projects: the rewrite flow (`rewrite` branch)

1. In scratch or a `.txt`, paste or write the text, then click the **pen (Rewrite)**.
2. The text **slides left and becomes v1**, read-only. A copy lands on the right as the **draft**.
3. A project is created right then, with no save dialog. It goes under `~/Documents/Dovetail/<first few words>/` and can be renamed later.
4. If it came from scratch, scratch is cleared, with undo available. This is the default and easy to change.
5. Work in the draft. Autosave keeps the work-in-progress across many open/close sessions.
6. **Commit** whenever the writer decides it's worth a new version. Commits are never automatic. The version number goes up and the draft becomes the new left-hand reference. Condensing is just another round of the same thing.

### Project format

```
Nyx/
  Nyx.dovetail ← JSON manifest: name, ideas, feeling notes, paint ranges per version. Double-clickable.
  draft.txt   ← current text, readable in anything
  .git/       ← hidden; one commit per version
```

Nobody has to touch git by hand.

### Commit check

Before committing, a small dialog shows:
- Token and word changes.
- Ideas carried, cut on purpose, and **missing**.
- A "Heads up" when an idea has no text left. The options are Go back, Mark as cut, or Commit anyway.

## 8. Ideas: tracking meaning across versions (`rewrite` branch)

This is what makes the app different. It's the agreed direction, with details to be refined while building.

- **Ideas** are named concepts like "Autonomy" or "Slow burn". Each one has a colour.
- **Two levels:** topics (paragraph-level, such as "Dialogue rules", and possibly mapped to XML sections) hold ideas.
- **Brushes:** pick an idea and paint its text in the old version. While that brush is active, anything typed in the draft gets painted with it automatically. Switching brushes mid-sentence splits the sentence between ideas. Text can also be selected and turned into an idea on the fly.
- **Paint sticks to the text, not the line.** It survives edits, merges and moves, and carries across commits.
- **Gutter stripes:** a thin coloured stripe beside each paragraph shows which ideas live there.
- **Idea strip:** a slim row of chips along the bottom of a project. Each chip shows the idea's colour, its name, a small old/new bar and `old% → new%`. The active brush is highlighted there.
- **Idea weights** (the key view): each idea's share of the whole prompt, as a % and in tokens, old vs new. It rolls up to topics.
  - An **Unpainted** row covers untagged text.
  - Text painted with two ideas counts toward both, so totals can go over 100%. That's useful for spotting packed lines.
  - An idea that drops to **0%** is flagged as missing.
  - It can be marked **cut on purpose** to quiet the flag.
- **Feeling notes:** each idea carries a short note in the writer's own words, like "warm but guarded". It's shown next to the cursor while that brush is active. The note can change between versions, and history keeps every version of it.
- **Merge and split ideas:** combine two ideas into one with a new note, keeping where it came from in history, like a git merge. Splitting works the other way round.

## 9. Assistant pane

- A pane that opens on the right when called. Its toggle is in the status bar, and `Ctrl+L` opens and closes it.
- **Drawn like a terminal transcript** (mockup A, 2026-10-18), in keeping with the settings.toml-style Settings: one 13px mono size, no bubbles, cards or chips. `#` comment lines at the top give the model, "suggests only", what it sees, with a `new chat` word on the right. Questions follow a `>` in `accent-text`, replies are plain `fg` text, tool use is `fg-subtle` lines, and each waiting edit is `propose_edit(line N)` in `accent-cool`, the reason as a `#` comment, and `reject` as a word that frames on hover, like Settings' values. The change itself shows only in the document (2026-10-19). `# Ctrl+Enter accepts them all` and `# Ctrl+Backspace rejects one` sit above the composer while edits wait, over `# N suggestions` with `accept` and `reject all` words. The composer is a `>` prompt with no box; Enter sends, and `stop` shows while a reply streams.
- **Available everywhere** (2026-10-17): scratch, plain `.txt` files and projects alike. It's a general assistant to chat with about whatever is being worked on, not a project-only feature.
- **Tool-capable:** it works through function calling rather than a fixed reply format. Tools let it read the document and the selection, search it, count tokens, propose edits and, in a project, read any version, the ideas, the feeling notes and the weights. The app runs each tool call and sends the result back until the model gives its answer.
- **Context:** in a project, it can always see everything: both versions, every idea, the feeling notes and the weights. In a plain doc, it sees the document.
- **Code and config too** (2026-10-18): the instructions name the kind of file open (a shell script, a YAML file, ...) and ask for its indentation and style to be kept. A proposed edit is narrowed to the lines that change, dropping whole lines the model copied around it, and within one line to the words that change, so the red and green in the document show only those. In a checked file (JSON, YAML, TOML, INI, shell) that is valid, an edit that alone would make it invalid still shows, but the tool's result tells the model what breaks.
- **Suggest-only in v1.** Proposed edits (from its propose-edit tool) show up in the document, the text taken out on a see-through red and struck through, the text put in on a see-through green, and are rejected piece by piece in the chat or with Ctrl+Backspace, then accepted all together, as one undo step, with Ctrl+Enter or the `accept` word (2026-10-22: no accepting one at a time, since Ctrl+Z takes them back). The next question's note tells the model which were accepted and rejected. In a project, accepted text takes on the idea's colour, so tracking is never lost.
- It can answer questions like "does this still feel warm but guarded?" or "which idea shrank most since v3?"
- **Backend: any OpenAI-compatible API** (decided 2026-10-17), so it can point at any provider: Claude via a compatible endpoint, OpenRouter, Ollama, LM Studio, llama.cpp, vLLM. Settings hold the base URL, the API key (stored in the system keyring: the Secret Service on Linux, Credential Manager on Windows; on macOS, and on Linux with no keyring running, in settings.toml readable by its owner only, because the Keychain ties an item to the app's code signature and our ad-hoc signature changes every build, so it asked for the login password at every launch; 2026-10-22, issue #16) and the model name. The default request format is the Responses API (`/v1/responses`) (2026-10-17); a setting switches to Chat Completions (`/v1/chat/completions`) for servers that only speak that. It's plain HTTP from Rust, with no SDK. Streaming replies. Keep the shared context (both versions, ideas, notes, weights) at the start of the prompt so providers that cache prompt prefixes keep repeat questions cheap.

## 10. Settings

A settings panel that opens over the app, from the menu or `Ctrl+,`, in whichever window it was asked for (scratch, a `.txt`, or a project on the `rewrite` branch), covering the whole text area edge to edge, between the window controls and the status bar (2026-10-18: not a separate window, and not a card floating over the dimmed text). It is laid out like `settings.toml` in the editor's own type (2026-10-18, so it reads as part of the editor rather than a form): a `[section]` line per group, then one setting a line, its key name in the TOML key colour, `=`, the current value in its TOML colour (strings aqua, numbers yellow, on and off orange) with the other choices dimmed beside it, starting where the text does. There are no explanatory `# comments` (2026-10-24: they only repeated the key names); a `# note` follows a value only to say how the connection test went or why the API key couldn't be read or saved. A saved key shows as dots in its field. The first line is a `# version 0.1.6` comment, the running build's version (2026-10-24). The status bar stays, showing the settings file's path and a dot for whether it saved. It scrolls when taller than the window, with the bar at the right edge like the editor's; Esc, `Ctrl+,` or the close glyph at the end of its first line closes it (2026-10-18: Esc alone wasn't enough). While it's open, typing goes only to its fields and the document's shortcuts are off. Changes apply instantly, and other open windows pick them up too. Settings are stored in `settings.toml` in the app's config folder, so they can be edited by hand (a save from the app writes over only the values that changed, so comments and keys it doesn't know stay, 2026-11-13): `~/.config/<app>/` on Linux, `~/Library/Application Support/<app>/` on macOS, `%APPDATA%\<app>\` on Windows. The status bar shows the exact path while the panel is open, and clicking it opens the file in the window (2026-11-13).

| Section | Settings |
|---|---|
| Appearance | Theme (Gruvbox dark / light / follow system), font, font size (default 14), reading mode (Full width, default, or Comfort with a character width) |
| Editor | Tab inserts N spaces (**default 4**, never tabs), word wrap (**on** by default), line numbers (**off** by default, Ctrl+Shift+L), XML and macro colouring, the rules scratch follows (Markdown, default, or plain) |
| Saving | Autosave timing (the `rewrite` branch adds the projects folder) |
| Assistant | Base URL, API key (keyring; settings.toml on macOS), model, request format (Responses, default / Chat Completions), test connection |
| Window | Window controls: Auto / Always show / Always hide (Linux and Windows; macOS always shows its own) |
| Shortcuts | Every keyboard shortcut, grouped (files, view, find, editing, assistant) and written the way this OS writes them, for reference only: they can't be changed yet (2026-10-19) |

## 11. Counting

- Word and token counts update live (in both panes of a project, on the `rewrite` branch).
- The token count is an estimate, one token per four bytes (`core/counts.rs`): within about a tenth of o200k, Claude and Gemini on prose and code, with no vocabulary to ship or load. An exact o200k count is a `rewrite` branch concern, where the idea weights need it.
- Later: count `{{macros}}` separately from real text, since they expand at runtime.

## 12. Tech direction (not locked)

- **Pure Rust is preferred.** Startup is fast, and there's no markdown or rich-text requirement, so plain text with colouring is well within reach.
  - UI candidates: **iced** (used by COSMIC, Linux-first) or **GPUI** (Zed's toolkit, excellent text, thinner docs). egui and Slint are possible but weaker for long text.
  - Tauri remains a fallback if a native editor gets too hard. It's slower to start.
- Likely crates: `git2` or `gix` for history, `tiktoken-rs` for counts, `serde` and `serde_json` for the manifest, `toml` for settings, `reqwest` for the OpenAI-compatible API, `keyring` for the API key, plus `notify`/`directories` as needed.
- **No name is hardcoded.** The app name (Dovetail), the config folder name (`dovetail`), the projects folder and the `.desktop`/MIME IDs all come from one constants module (`src/brand.rs`), so renaming later still means changing one file.

## 13. Suggested build order

1. **Plain editor:** a window, the scratch space with resume, autosave with the close guard, `.txt` open and save, the status bar, settings, and 4-space tabs.
2. **Projects:** Rewrite creates a project, two panes (read-only v1 and the draft), Commit with git, and `Ctrl+P` recent files.
3. **Ideas:** brushes, paint that survives edits, gutter stripes, the idea strip, weights, and the missing-idea flags.
4. **Commit check and feeling notes.**
5. **Claude pane** with suggest-only edits.
6. **Later:** Hyprland auto-sense polish, the XML-aware view, Gemini, prompt export, and idea merge/split.

`main` holds step 1, `Ctrl+P` recent files from step 2, and step 5 without its project parts. Steps 2 to 4 and the project parts of step 5 are on the `rewrite` branch (2026-10-18).

## 14. Still open

- Whether scratch should clear or keep its copy after a Rewrite. It clears, with undo, for now.
- How exactly paint should anchor to text so it survives heavy edits. This is a technical design question for the build.
- Whether Ln/Col and the other optional status items show up as Settings toggles.

## Parking lot

- Prompt export, as JSON with `content` and `post_history_content`.
- A diff-on-paste fallback, so paint carries over when text is edited outside the app.
