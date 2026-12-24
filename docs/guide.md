# Dovetail guide

Everything the [README](../README.md) leaves out: installing on each OS, every key, how saving works, setting up the assistant, and every setting.

## Install

Dovetail is built from this repository on your machine. First install what it needs:

- **Every OS**: Rust 1.91 or newer, through [rustup](https://rustup.rs) (Rust's installer, which
  also keeps it up to date). On Omarchy and Arch: `sudo pacman -S rustup && rustup default stable`;
  elsewhere, follow rustup.rs. Then open a new terminal so `cargo` is found. If you already have
  Rust, run `rustup update` first; a distro's packaged Rust is often too old.
- **Linux**: a C compiler, because the libraries for HTTPS include C code:
  `sudo pacman -S --needed base-devel` on Arch and Omarchy, `sudo apt install build-essential` on
  Ubuntu. On Ubuntu, also the libraries that open a window:
  `sudo apt install libxkbcommon-x11-0 libwayland-client0 libvulkan1` (Arch and Omarchy have them).
  The Save dialogs need a file-chooser portal (xdg-desktop-portal with its -gtk, -gnome or
  -kde backend) or `zenity`. GNOME and KDE come with one; on Hyprland, Sway and other tiling setups,
  install `xdg-desktop-portal-gtk` next to the compositor's own portal. Without one, Save as
  does nothing. Ctrl+O is the app's own and needs neither.
- **macOS**: Xcode's command line tools: `xcode-select --install`.
- **Windows**: [Git](https://git-scm.com/download/win), which Windows doesn't come with. Then
  rustup-init.exe from rustup.rs: when it says the C++ build tools are missing, take its quick
  install (Visual Studio Community with those tools), or install Visual Studio Build Tools with the
  "Desktop development with C++" workload yourself. On ARM64 Windows, also add the "C++ Clang
  Compiler for Windows" component in the Visual Studio Installer.

Then, in a terminal:

```sh
git clone https://github.com/cavecomputing/dovetail.git
cd dovetail           # the repository's folder is called dovetail
scripts/install.sh    # Linux; on macOS, scripts/install-macos.sh
```

On Windows, run the last step in PowerShell, in the `dovetail` folder:
`powershell -ExecutionPolicy Bypass -File scripts\install-windows.ps1`.

The first build downloads and compiles every library the app uses, so it takes a few minutes. The
scripts look for the build in the repository's own `target/` folder, so unset `CARGO_TARGET_DIR`
(or a `build.target-dir` in your Cargo config) before running them.

- **Linux**: the binary goes to `~/.local/bin/dovetail`, the icon under
  `~/.local/share/icons/hicolor/`, and a `.desktop` entry in `~/.local/share/applications/`, so app
  launchers find Dovetail and file managers offer it for text, Markdown and config files and shell scripts.
- **macOS**: you get `~/Applications/Dovetail.app` (signed ad hoc, so no Apple developer account is
  needed) and a `dovetail` command in `~/.local/bin`. The app can't be a file's "Open With" app
  yet, so open files from the terminal or from inside the app.
- **Windows**: `dovetail.exe` goes to `%LOCALAPPDATA%\Programs\Dovetail\`, with a Start Menu entry,
  and Dovetail joins the "Open with" list for `.txt`, Markdown and config files (`.json`, `.yaml`,
  `.yml`, `.toml`, `.ini`, `.cfg`, `.conf`) and shell scripts (`.sh`, `.bash`).

To run `dovetail` from a terminal, its folder must be on your `PATH`: `~/.local/bin` on Linux and
macOS, `%LOCALAPPDATA%\Programs\Dovetail` on Windows. The scripts tell you if it isn't. On Linux
and macOS, add `export PATH="$HOME/.local/bin:$PATH"` to the end of `~/.bashrc` (or `~/.zshrc`)
and open a new terminal.

### macOS: the download

Each [release](https://github.com/cavecomputing/dovetail/releases) also has a macOS zip with
`Dovetail.app` in it, for Apple silicon and Intel Macs alike, so you don't need Rust. Unzip it and
drag the app into Applications. It is signed ad hoc, not by an Apple developer account, so the
first time you open it macOS says it can't check the app for malware: choose Done, then open
System Settings, Privacy & Security, and click Open Anyway at the bottom. After that it opens
normally. (Or, in a terminal, `xattr -dr com.apple.quarantine /Applications/Dovetail.app` once.)
The download doesn't add the `dovetail` terminal command; `scripts/install-macos.sh` does.

### Arch and Omarchy: a pacman package

Instead of `scripts/install.sh`, you can build a pacman package, so Dovetail is installed, updated
and removed like any other package. It lives in `packaging/arch/` and builds the latest `main` from
GitHub:

```sh
cd dovetail/packaging/arch
makepkg -si           # builds, then asks to install it and any missing dependencies
```

That puts `dovetail` in `/usr/bin`, with its icon and launcher entry under `/usr/share`. To update,
run `makepkg -si` there again (it fetches the newest commit); to remove it,
`sudo pacman -R dovetail-git`. Don't mix it with `scripts/install.sh`: if you used the script
before, delete `~/.local/bin/dovetail` and
`~/.local/share/applications/io.cavecomputing.Dovetail.desktop` first, or the old copy wins.

### Updating and uninstalling

To follow development on `main`, run `git pull` in the `dovetail` folder, then the same install script again. Your settings,
scratch and API key are kept. On Windows, close Dovetail's windows first, since Windows won't
replace or delete a running program. On macOS, the Keychain then asks once before handing over the
saved API key: choose Always Allow.

To uninstall on Linux, delete what the script installed:

```sh
rm ~/.local/bin/dovetail ~/.local/share/applications/io.cavecomputing.Dovetail.desktop
rm ~/.local/share/icons/hicolor/*/apps/io.cavecomputing.Dovetail*.svg
```

On macOS: `rm -rf ~/Applications/Dovetail.app ~/.local/bin/dovetail`. On Windows, close Dovetail's
windows and run the install command with `-Uninstall` on the end. It builds first to learn the
names, so it needs the repository and Rust still in place.

Uninstalling leaves your settings, scratch and any saved API key where they are; to delete the key,
clear its field in Settings first.

## Run

```sh
dovetail              # opens scratch (or start it from your app launcher)
dovetail notes.txt    # opens that file; a name with no file yet opens empty, and the file (and
                      # any folder missing above it) is created once you type, so a typo leaves nothing
dovetail ~/notes      # a folder: opens scratch with Ctrl+O's list of that folder, to pick a file
dovetail web1:/etc/hosts   # opens a file on an SSH host (see Files over SSH)
dovetail web1:notes/todo.md   # the same, from your home folder there
dovetail --update     # replaces this app with the latest release, if there is a newer one
dovetail --help       # prints these, and --version the version
```

In Settings (`Ctrl+,`), choose **Check for updates** beside the running version. This asks
GitHub for the latest stable [release](https://github.com/cavecomputing/dovetail/releases).
Nothing downloads beyond release information until you choose **Install update**. You can close
Settings and keep editing while it works. Reopen Settings to see the result. **Restart to finish**
means you can close and reopen the app when you're ready. Open windows keep running their old version.

`--update` checks and installs in one step. Both use the same build for your system (Linux and
Windows on x86_64, and macOS), check it against GitHub's checksum and run it with `--version`
before replacing the app. The install folder must be writable. For package installs, use your package manager (see the Arch steps above).
On Windows
the old `dovetail.exe` is renamed `dovetail.exe.old` (a running program can't be deleted) and
cleared by the next update, and the command-line result shows in a message box, since the app has no console.

**Scratch** is one continuous notepad that comes back exactly as you left it: text, cursor and
scroll position. It is a plain `scratch.txt` in the data folder (on Linux,
`~/.local/share/dovetail/scratch.txt`), readable without the app.

**One document per window.** Each launch is its own window and process, which suits tiling window
managers. Opening from inside the app (Ctrl+O, Ctrl+P, the ☰ menu, Ctrl+0 for scratch, or
dropping a file from a file manager onto the window) swaps the document in the same window: the one
you're leaving is saved first, and if that save fails, or the new one can't be opened, the window
stays as it was and the status bar says why. A document is edited in one window at a time: a second window on the same file, or on scratch, opens
read-only and says why, and opening one that another window has open is refused.

**A file reopens where you left it**: the cursor and the view come back as they were, for the last 50 files (kept in `places.json` in the data folder). If the file got shorter in between, the cursor goes to the nearest spot that still exists.

**Opening** (Ctrl+O) shows a box holding a path, starting at the open file's folder (from scratch,
the folder of the newest recent file on this computer, or your home folder with none), with
what's in that folder below it, 14 rows at a time: ↑ and ↓ go through the whole folder, and the
list scrolls with them. Type to narrow the list by name (hidden files show once you type
a `.`). Enter, Tab, → or a click on a folder goes into it, and Enter or a click on a file opens
it in this window. ← goes up a folder, with the one you left highlighted, and with nothing typed
after the last `/` the first row is `../`, which does the same.
A folder dropped on the window opens this list on it. A name that matches nothing in the folder is a new file: Enter opens it empty in this window, and
it is created once you type, so no save dialog is needed for a new file beside the others.
The rows are always this computer's folders. A host from your SSH config and a colon at the
start of the box (`web1:`) is a folder on that host instead: see
[Files over SSH](#files-over-ssh).

**The status bar**, left to right: the ☰ menu (New window, Open, Open recent, Save as (in scratch, Save to a file and Save selection as), Undo,
Redo, Find, Replace, Go to line, Line numbers, Word wrap, Settings, Scratch; Ctrl+P and Open recent list the recent files), the save dot, any problem
in orange (a failed save, a file that isn't valid JSON, say), and the file's path (or Scratch); on
the right, words and tokens (of the selection while some text is selected: `12 of 44 words`), the line and column if switched on, then the assistant button. The token count is an estimate, one token for every four bytes of the text (hover to
see that), which is within about a tenth of what OpenAI's, Claude's and Gemini's tokenizers count on prose and code.

**Markdown** files (`.md` and `.markdown`) open like `.txt` files: type `notes.md` as the name in the Ctrl+O picker or Save as to make one. Those two save
a name exactly as you type it, whatever its extension (`test.sh` stays `test.sh`). They are coloured
as you type: headings, list markers and task boxes, quotes, code, bold, italic, struck text and
links. Nothing is rendered: the text stays exactly as typed, markers and all. Enter continues a
list or a quote, Tab nests a list item, and Ctrl+B and Ctrl+I put in bold and italic markers (see
[Keys](#keys)). `.txt` files stay plain. Scratch follows Markdown's rules too, unless `scratch_syntax` in
Settings is set to `plain`.

**JSON** files (`.json`) open the same way and are coloured as you type:
keys in blue, strings in green, numbers in yellow, and `true`, `false` and `null` in orange. Tags
and `{{macros}}` inside strings are still coloured. A moment after you stop typing, the file is
checked: if it isn't valid JSON, the status bar says where and why, such as `Invalid JSON at line
12, column 5: expected , or }`. The command palette (Ctrl+Shift+P) has **Format JSON** (each value
on its own line, indented by your Tab setting) and **Minify JSON** (all on one line). Both change only the spaces and line
breaks between values, so keys keep their order and numbers their digits, and Ctrl+Z undoes either
in one step. Neither runs on invalid JSON: the status bar says it can't, next to the problem.

**Config files** are coloured and checked the same way: YAML (`.yaml`, `.yml`), TOML (`.toml`)
and INI (`.ini`, `.cfg`, `.conf`). Keys are blue, strings green, numbers yellow, `true`, `false`,
`null` (and YAML's `yes`, `no`, `on`, `off`) orange, comments grey, and INI sections and TOML
tables yellow and bold. The text of a YAML block (`prompt: |`) and of a TOML `"""` string is
coloured as text, so a line inside one that looks like a key isn't. If the file stops being valid,
the status bar says where and why, as for JSON. INI has no single standard, so the check only asks
that each line is a `[section]`, a `key = value` (or `key: value`), a `;` or `#` comment, or
indented to carry on the value above it. There's no Format for these: rewriting them would lose
your comments and layout.

**SSH config files** are known by where they live, since none has an extension: `~/.ssh/config`,
any file in `~/.ssh/config.d/`, and the system's `/etc/ssh/ssh_config` and `sshd_config` with
their `.d` folders (on every OS, as long as the folder is called `.ssh`). `Host` and `Match` lines
are yellow and bold, like INI sections, other keywords blue, numbers yellow, `yes`, `no`, `ask`,
`accept-new` and ssh's other fixed words orange, and the rest of a value green. The check asks
that every line is a comment or a keyword with a value, that the keyword is one OpenSSH knows
(`ssh` refuses to run on one it doesn't, so a typo like `IdentityFiel` is named in the status
bar), and that quotes close. One keyword list serves `ssh_config` and `sshd_config` both. The command palette has **New Host block**: it puts a `Host` block
with `HostName`, `User` (your login name), `Port` and `IdentityFile` after the caret's line, a
blank line either side, with the host's name selected so you can type it straight away. Tab at
the end of a line's first word finishes the keyword: `identityf` and Tab gives `IdentityFile `
with its proper spelling and a space, `Hostb` grows to `Hostbased` (what the several matches
share), and where nothing matches Tab indents as usual.

**Shell scripts** (`.sh`, `.bash`, or a file with no extension whose first line is a `#!` naming
`sh`, `bash` or `dash`, such as `#!/usr/bin/env bash`) are coloured too: keywords like `if`,
`then`, `for`, `do`, `case` and `local` orange, `$variables` and `${…}` blue (also inside `"…"`
strings), strings green, assignments (`NAME=`) and function names blue, and comments grey. A
here-document (`cat <<EOF`) is coloured as text down to its closing word. A moment after you
stop typing, the script is checked with `bash -n` (which reads it without running anything), and
the status bar shows the first error, such as ``Shell syntax error at line 4: syntax error near
unexpected token `fi'``. On Windows scripts aren't checked, since `bash` there usually starts WSL.

Files should be UTF-8, which almost every editor writes today. Any other text file (Latin-1, or
UTF-16 with a byte order mark) opens read-only, so you can read it: the status bar says "Read-only:
not UTF-8", and bytes that aren't text show as �. Nothing is saved back, so the file is never
touched; Save as writes a UTF-8 copy. A binary file (a program, an image) has nothing to read, so it
isn't opened, and the status bar says "binary file, not text". A file keeps its line
endings and any byte order mark, the invisible character some Windows programs put at the start.
For mixed endings the editor matches lines to the original, using the most common ending for new lines.

Turn on `show_whitespace` in Settings to see tabs as arrows and spaces as dots. Tabs and trailing
spaces are orange. The status bar shows the file's line endings (LF, CRLF, CR or Mixed). These
marks only appear on screen. They don't affect selection, copying or saving.

Where things live:

| | `settings.toml` | Scratch, recent files, where each file was left, locks (small files that stop two windows editing one document), and in `remote/` the edits that haven't reached an SSH host yet |
|---|---|---|
| Linux | `~/.config/dovetail/` | `~/.local/share/dovetail/` |
| macOS | `~/Library/Application Support/dovetail/` | the same folder |
| Windows | `%APPDATA%\dovetail\` | `%LOCALAPPDATA%\dovetail\` |

### Recover an earlier save

History starts off. With a saved local file open, go to **Settings → saving → View history**,
then **Enable for this file**. This applies only to that file's path. On subsequent edits the
editor keeps up to five previous saves, newest first. Copies survive a restart. To bring one
back, return to **View history** and choose **Restore** beside its age and preview. The text
changes in the current window and autosaves as usual. Ctrl+Z undoes the text change.

Copies include the file path and contents in **plain text** under `recovery/` in the data
folder above. Leave history off for sensitive files. Common private paths such as `.ssh/`,
dotfiles, `settings.toml`, key files and certain credential names are excluded, but the editor
can't identify every secret. To stop and remove copies, choose **Turn off and clear history**
and confirm **Delete copies**. Do this before reusing a path for sensitive material.

History skips files over 256 KiB, scratch, untitled windows, rewrite drafts and files on SSH
hosts. Saving the document takes priority if a recovery copy can't be written. Keep separate
backups of important files.

## Keys

Shortcuts are written with Ctrl; on macOS use ⌘ (the app's menu and hints show them that way).

| Key | What it does |
|---|---|
| Ctrl+N | New window: a second window, empty and ready to type in, with nothing asked. It is called Untitled 1, 2, ... until Ctrl+S (or Save as) asks where to save it. Closing it with nothing typed leaves nothing behind; text you typed is kept in the app's data folder and is listed under Recent as `untitled-N.txt`. This window is left as it is |
| Ctrl+O | Open a file in this window: Enter or → goes into a folder, ← goes up one, Enter opens a file |
| Ctrl+P | Scratch and the most recent files, numbered 0 (scratch) to 9: type part of a name or its folder to find any of the last 50 files opened, ↑ and ↓ to choose, Enter to open. With nothing typed a row's number opens it; Ctrl+number does at any time |
| Ctrl+Shift+P | The command palette: the tools for the kind of file open (Format JSON and Minify JSON in a `.json` file, New Host block in an SSH config). Type part of a name, ↑ and ↓ to choose, Enter to run |
| Ctrl+0 | Back to scratch in this window (if another window has it, the status bar says so instead) |
| Ctrl+S | Save now; in scratch, save to a file |
| Ctrl+Shift+S | Save as; in scratch, save the selected text to a file of its own |
| Ctrl+R | Rewrite: edit a copy beside the original (see [Rewriting](#rewriting)); again to pause it |
| Ctrl+Shift+R | Reset the rewrite's copy to the file as last saved |
| Ctrl+W | Close the window, once the latest save is written |
| Ctrl+F | Find (text selected on one line becomes the search). Case is ignored unless you switch on Match case (the Aa button); the button next to it finds whole words only. In the find box, Enter and Shift+Enter step through the matches; Esc closes, leaving the match selected. A match out of view goes to the middle of the window. When what you type stops matching, the cursor goes back to where it was before the search |
| F3 and Shift+F3 | Select the next or previous match of the last search, with the find bar open or closed (⌘G and ⇧⌘G on macOS); with nothing searched yet, open the find bar |
| Ctrl+Shift+F | Find and replace: the find bar with a Replace box under it (Tab moves between the two). In the Replace box, Enter replaces the selected match and goes to the next one, and Ctrl+Enter replaces them all, as one Ctrl+Z |
| Ctrl+G | Go to line: type a line number and the text jumps there as you type; Enter goes back to the text with the caret at the start of that line, Esc closes the box. On macOS it's ⌃G, since ⌘G is the next find match |
| Ctrl+= and Ctrl+- | Bigger or smaller text; Ctrl and the mouse wheel do the same. This is the Font size setting (9 to 40), so every window follows and it is remembered |
| Ctrl+, | Settings |
| Ctrl+L | Open or close the assistant pane |
| Ctrl+Shift+L | Line numbers on or off. This is the Line numbers setting, so every window follows and it is remembered |
| Ctrl+Shift+E | Word wrap on or off (also in the ☰ menu). This is the Word wrap setting, so every window follows and it is remembered |
| Esc | Close the menu, the right-click menu, the switcher, the command palette or Settings, or else the go to line box, the find bar, or Ctrl+D's extra selections, and put the keyboard back in the text (from the assistant's box, say) |
| Tab | Insert spaces at the cursor, never a tab character (text selected within one line is replaced); with several lines selected, indent each. In an SSH config, at the end of a line's first word, finish the keyword instead. In a Markdown file, on a list item it indents the whole line instead, nesting the item; a numbered item starts its new level at 1 (or counts on from the item above it there) and the items after it close up |
| Shift+Tab | Unindent the line, or each selected line. In a Markdown file a numbered item that moves out takes the next number of the level it returns to, and the items after it are numbered again |
| Enter | New line, indented like the line the cursor is on (as far as the cursor). On a line of only spaces, the spaces move down too, so the line left behind is empty. In a Markdown file, on a list item or quote it starts the next one: the same bullet, the next number (the numbers below it close up), an empty `[ ]` task box, the same `>`. On an empty item it ends the list instead: an indented item moves out a level, any other loses its marker. At the end of a ```` ``` ```` (or `~~~`) line that opens a code block nothing closes yet, it puts the closing fence in below, with the cursor on the line between. In fenced code it's a plain new line. In a shell script or JSON file it knows about blocks (see below) |
| Shift+Enter | New line, indented like Enter's, but never a new list item |
| Backspace | In the spaces at the start of a line, delete back to the previous indent, so one press takes back a Tab; in a shell script or JSON file, between an empty pair such as `()` or `""`, delete both; anywhere else, one character |
| Ctrl+Backspace and Ctrl+Delete | Delete the word before or after the cursor (or just the selection). On macOS these are ⌥⌫ and ⌥⌦, and ⌘⌫ and ⌘⌦ delete to the start and end of the line |
| Home | Go to the line's first letter, past its indent; pressed there, to the very start of the line. Shift+Home selects the same way (⌘← and ⇧⌘← on macOS) |
| Alt+↑ and Alt+↓ | Move the line, or every selected line, up or down past the next one (⌥↑ and ⌥↓ on macOS) |
| Ctrl+Shift+D | Duplicate the line, or every selected line: the copy goes just below, and the cursor moves onto it |
| Ctrl+Shift+K | Delete the line, or every selected line |
| Ctrl+D | Select the word at the cursor; press again to also select the next place it appears (matching case and whole words; with part of a word selected, anywhere), going round to the top after the end. Typing, pasting, Backspace, Delete and Enter then change every selected place at once, each press its own Ctrl+Z. Moving the cursor or Esc lets the extra places go |
| Ctrl+B and Ctrl+I | In a Markdown file, bold (`**`) or italic (`_`, or `*` inside a word): put the markers around the selection, or with nothing selected a pair with the cursor between. Pressed again, they come off |
| Ctrl+/ | In a shell script or a YAML, TOML, INI or SSH config file, comment out the line, or every selected line, with `# ` at their shared indent. When they are all comments already, it takes the `#` off instead |
| Ctrl+Z | Undo (also in the ☰ menu) |
| Ctrl+Shift+Z or Ctrl+Y | Redo (also in the ☰ menu) |
| Ctrl+A, C, X, V | Select all, copy, cut, paste. With nothing selected, Ctrl+C and Ctrl+X take the whole line, and Ctrl+V then puts it in above the line the cursor is on |
| Mouse wheel, touchpad | Scroll; a touchpad moves the text as far as your fingers. With word wrap off, Shift and the wheel (or a sideways swipe) scrolls sideways along long lines. At the end of the text the view scrolls on until the last line is halfway up the window, so the end of a long text needn't be typed on the window's bottom edge; lines typed there keep that height |
| Mouse drag | Select text; from a double click by whole words, from a triple click by whole lines. Held past the top or bottom of the editor, the view scrolls (faster the further out) and the selection keeps growing |
| Shift+click | Select from the caret, or from where the selection began, to the click |
| Middle click | On Linux, paste the text last selected with the mouse, in this window or another app, where you click |
| Ctrl+Enter and Ctrl+Backspace | Accept or reject the assistant's suggestion the cursor is on, or else the first one; with Shift, all of them. While suggestions wait these keys do only this |
| Enter, in the assistant's box | Send (Shift+Enter starts a new line) |

**In shell scripts and JSON files**, typing helps with blocks, as in a code editor:

The same goes for the lines inside a Markdown code block that names its language (` ```json `,
` ```yaml `, ` ```sh `, ` ```bash `), but not for its fence lines or a block with no language.

- A bracket or quote closes itself: typing `{` gives `{}` with the cursor between, and typing the
  `}` when you get there steps over the one already in. Script files pair `( [ { " '` and the
  backtick, JSON files `[ { "`. With text selected, the pair goes around it. A quote right after a
  letter (`it's`) and a bracket right before a word are typed on their own.
- Enter after a line that opens a block indents the new line a step: after `{`, `[` or `(`, and in
  a script after `then`, `do`, `else`, `case … in` and a case's `pattern)`. After a case's `;;` it
  goes back a step. Enter between a pair like `{}` puts the closer on its own line below, with the
  cursor on an indented line between.
- Enter on a line that ends a block lines it up with the block's start, wherever you typed it:
  `}`, `]` and `)`, and in a script `fi`, `done`, `esac`, `else` and `elif`.

**In YAML files**, Tab, Shift+Tab, Backspace in an indent and Enter step by the file's own indent
(the smallest one it has, so 2 in most files) rather than the Tab setting; a new file, or one with
nothing nested yet, uses 2. Enter after a key with no value (`web:`), a block (`run: |`) or a bare
`-` indents the new line a step, and after a list item that starts a mapping (`- name: web`) the
next line lines up under `name`.

While Settings is open, only Esc, Ctrl+W, Ctrl+=, Ctrl+-, Ctrl+Shift+L and Ctrl+Shift+E (and ⌘M on macOS) work.

macOS also has ⌘↑ and ⌘↓ (start and end of the text, with ⇧ to select), ⌘G and ⇧⌘G (its keys for
F3's next and previous match), ⌘M (minimise) and ⌘Q (closes the window, waiting for the save like any close).

## Saving

- Everything autosaves, scratch included, half a second after you stop typing (adjustable in
  Settings). The dot at the left of the status bar is aqua when saved, pulses yellow while saving,
  and turns orange with the reason if a save fails. Dovetail tries again after each pause, so the
  dot turns aqua once the cause is fixed.
- A save is written whole or not at all, so a crash mid-save never leaves half a file.
- Logging out or shutting down with a window open still saves what you typed last, before the
  app goes.
- **Ctrl+S** writes now instead of after the pause. In scratch, which has no file, it asks where to
  save one, suggesting a name from the first words (ending in `.md` while scratch follows
  Markdown, so the file keeps its colours, or `.txt`): the window becomes that file and scratch is
  emptied. The next scratch window opens empty, and Ctrl+Z there brings the text back.
- **Right-click** in the text opens a menu of cut, copy, paste, select all, undo, redo, find,
  duplicate and delete lines, and what suits the file: comment lines in a script or config file,
  bold and italic in Markdown, Format JSON, New Host block, and save selection as in scratch. A
  row that doesn't apply yet (cut with nothing selected, undo with nothing to undo) is greyed out.
  With some text selected the right click leaves it selected; otherwise it puts the caret there.
- **Save selection as** (Ctrl+Shift+S in scratch, the right-click menu, or the menu) saves only the selected text to a
  new file, for notes that have turned into their own thing. It suggests a name from the
  selection's first words, writes the file, takes that text out of scratch (the rest stays), and
  opens the new file in the window, as Ctrl+O would. Ctrl+0 goes back to scratch, where Ctrl+Z
  puts the text back (the file is left as it is). With nothing selected, nothing is saved and the
  status bar says so.
- **Scratch keeps its Ctrl+Z history across restarts**: closing and reopening scratch (or saving
  it to a file) leaves the undo steps as they were, up to the last 1000 steps or about a megabyte
  of changed text. If `scratch.txt` was changed outside Dovetail in between, the history no
  longer fits it and is dropped. It is kept in `scratch-undo.json` beside `scratch.txt`. Redo steps are not kept: after a restart
  Ctrl+Z works, but there is nothing to redo.
- **Save as** (Ctrl+Shift+S) moves the text to a new file and keeps editing there, undo history and
  all. Typing that hasn't autosaved yet is written to the old file first, so the old file keeps the
  text as it was at that moment; later edits go only to the new file.
- **Closing waits for the save.** If it fails, the window stays open and the status bar says why.
  Fix the cause, or use Save as to put the text somewhere that works (or Reload or Keep mine, for a
  file changed outside), then close again.
- **A file changed outside Dovetail** (by another editor, or a `git checkout`) is not saved over.
  When the window gets the keyboard back and everything in it is saved, it reads the file again
  and says so in the status bar; the cursor stays where it was, and Ctrl+Z brings back the text
  the window had. With an edit not saved yet (or a rewrite or suggested edits open) it reloads
  nothing by itself: Dovetail checks just before each save, so it notices the next time you type.
  The status bar then says the save failed and offers Reload (take the file on
  disk; Ctrl+Z brings your text back) or Keep mine (write your text over it). Until you choose,
  Ctrl+S does nothing and the window won't close. A file deleted outside is written again at the
  next save. Scratch has no such check, so don't edit `scratch.txt` elsewhere while its window is
  open.
- **A file you can't write** opens read-only: the text is dimmed, the status bar says why, and you
  can still scroll, select and copy. Save as writes it to a file you can write and carries on
  editing there.

## Files over SSH

Dovetail opens files on the computers you reach with `ssh` and saves them back, without
mounting anything. A file there is written `host:path`, the way rclone and scp write one: the
colon is what says it is on a host. Without a colon, a path is on this computer.

- **Opening.** In the Ctrl+O picker, clear the box and type a host and a colon: `web1:`. The
  host is a name from your SSH config (`~/.ssh/config`), or anything else `ssh` would take, such
  as `you@10.0.0.5`. The rows are then your home folder there, and the box shows its whole path,
  `web1:/home/you/`. From there folders and files work as they do on this computer, and Enter on
  a file opens it. A path after the colon goes straight to it: `web1:notes/` is from your home
  folder (so is `web1:~/notes/`), and `web1:/etc/` is from the top. A file's whole name and
  Enter (`web1:notes/todo.md`) opens it without waiting for the rows. Each folder is asked for
  over ssh, so its rows take a moment; if the host can't be reached, the line under the box says
  why and Enter asks again. To get back to this computer's folders, type a path without a colon,
  such as `~/`. The file is shown in the status bar, in Ctrl+P and in the recent files as
  `web1:/path/to/file`, and reopens where you left it.
- **A name on this computer with a colon in it** is still found: in the picker a folder's path
  comes before it (`~/notes/a:b.txt`), and only a host at the very start of the box counts. From
  a terminal, `dovetail a:b.txt` opens the file if it is there; to make a new one by that name,
  write `./a:b.txt`. On Windows one letter and a colon is a drive, never a host.
- **How it connects.** It runs the `ssh` program your terminal does, so every setting in your
  config applies: ports, users, jump hosts, keys, the agent. It never asks for anything, so the
  host has to let you in with a key or the agent, with no password, and you must have connected
  once before so its host key is known. Otherwise the status bar says which of those it was.
  `ssh` comes with Linux and macOS; on Windows it is the OpenSSH client, usually installed
  already on Windows 10 and 11 (if not: Settings, Optional features).
- **One connection, kept open** (Linux). The first folder listing, open or save on a host
  connects and logs in. The ones after it go over that same connection, which stays open until
  two minutes after its last use, so they are near instant, in every Dovetail window. If it
  drops, the next request connects again. If your ssh config already shares connections for a
  host (a `ControlPath`), yours is used and Dovetail adds nothing of its own.
- **Saving** works like any file: autosave after a pause, Ctrl+S to send now, and the dot says
  how it went. Each save sends the whole file to a temporary file beside the real one on the
  host. The host checks that all of it arrived, and only then renames it over the real file, so
  the host holds the old file or the new one, never half of one. The file keeps its permissions,
  and a link stays a link.
- **A connection that drops** costs you nothing. Before a save is sent, the text and its Ctrl+Z
  history are written on this computer, and deleted once the host confirms. If the host can't be
  reached the dot turns orange with the reason, and Dovetail tries again every five seconds
  while the window is open. Closing the window tries once more; if the host still doesn't take
  it, the status bar says so, and closing a second time leaves the text on this computer. The
  next launch says which file has edits that never arrived, and opening it brings them back,
  Ctrl+Z history included, and sends them. The same holds if the app is killed or the computer
  shuts down mid-save.
- **A file changed on the host** since you opened it is not saved over. The status bar offers
  Reload and Keep mine, as for a file changed on disk (see [Saving](#saving)). Files are compared
  by a checksum of their contents, so this is exact, and a save whose answer got lost on the way
  back is recognised as yours the next time.

What it doesn't do, so you know:

- No passwords or key passphrases typed into Dovetail: use a key and `ssh-agent`.
- The host needs a Unix-like shell with `sh` and `cksum` (any Linux, macOS or BSD; not a Windows
  host, and not some very small embedded systems).
- On macOS and Windows every folder listing, open and save is its own connection. On macOS you
  can have ssh reuse one: `ControlMaster auto`, `ControlPath ~/.ssh/cm-%C` and `ControlPersist
  10m` under `Host *` in your config.
- Files up to 32 MB, since each save sends the whole file. No `sudo`: you edit what your login
  can write, and anything else opens read-only.
- You can't create, rename or delete files on a host, or Save as to one (Save as to this computer
  works). Rewriting (Ctrl+R) is for files on this computer.
- If the network dies without a word (a laptop lid closed mid-save), the temporary file,
  `.save-….tmp` beside yours, can stay on the host until the host notices the connection is
  gone, and is deleted then. The real file is untouched either way.

## Rewriting

- **Ctrl+R**, the pen at the right of the status bar, or "rewrite" in the menu starts a rewrite of
  the open file (scratch has none, and in a window that has the file read-only you can't; the
  status bar says why). The window splits: the original on the left, read-only on a
  darker background with its text and colours faded and no caret (you can still scroll, select
  and copy), and a copy on the right that you edit.
- The copy autosaves as usual, but to a draft of its own in the data folder, never to your file.
- The assistant knows it's a rewrite: it can read the original and list what the copy changes
  from it ("what did I change?"), and its suggestions apply only to the copy.
- The word and token counts show both sides, original first: `108 → 120 words · ~158 → ~170
  tokens`.
- **What you've changed is lit faintly as you type**, down to the letter: what you put in, green on the
  right; what you took out, red on the left. A line mostly rewritten lights whole. The save dot
  stays yellow while the copy holds anything the file doesn't.
- **Ctrl+S** writes the copy over the original, keeping the file's line endings, and the left side
  then shows what was saved: the lit changes clear and the save dot turns aqua. You stay in the
  split to carry on. If another program changed the file meanwhile, nothing is written: the left
  side shows the file as it is now, and a second Ctrl+S writes over it.
- **Pausing the rewrite** (Ctrl+R again, the pen, or "pause rewrite") goes back to the file as
  last saved. The copy is kept, and the next Ctrl+R picks it up again (the file opening later
  doesn't bring it back by itself). While one waits, the pen stays faintly lit and the menu says
  "resume rewrite".
- **Reset rewrite** (Ctrl+Shift+R, or the menu) puts the copy back to the file as last saved and
  keeps the split; Ctrl+Z takes a reset back. To be done with a rewrite, reset it and pause: a copy
  no different from the file isn't kept.
- **Ctrl+Z stays on its side of the rewrite.** In the copy it undoes only edits made in the copy,
  and after the rewrite ends it can't bring the copy's changes into the file.
- **Closing the window** mid-rewrite keeps the draft, and the original isn't touched. Opening the
  same document again brings the split back as it was left. Logging out or the app being killed
  writes the draft as the app goes; a crash loses at most the last half second of typing, and only
  from the draft.
- **If another program changed the file** while the rewrite was closed or paused, the status bar
  says so in orange when the copy comes back, and the left shows the file as it is now. The first
  Ctrl+S is refused, so you can look; a second one writes the copy over it.
- Save as mid-rewrite puts the copy in the new file and ends the rewrite; the original keeps its
  last save.

## The assistant

Ctrl+L, or the speech-bubble button at the right of the status bar, opens the assistant pane beside
the text (over it, in a narrow window). It works in every window, scratch or file.

**Setting it up.** Open Settings (Ctrl+,), copy a row into the assistant section, then press Test
connection:

| | Base URL | Model | Request format | API key |
|---|---|---|---|---|
| OpenAI | `https://api.openai.com/v1` | a model your account can use | responses | your OpenAI key |
| OpenRouter | `https://openrouter.ai/api/v1` | a name from openrouter.ai/models | chat completions | your OpenRouter key |
| Ollama | `http://localhost:11434/v1` | a name from `ollama list` | chat completions | none |
| LM Studio | `http://localhost:1234/v1` | the model's name in LM Studio | chat completions | none |
| llama.cpp (`llama-server`) | `http://localhost:8080/v1` | any name | chat completions | none |

These are starting points. A server on another computer works the same way, at its address, such as
`http://192.168.1.20:11434/v1`. Other servers work too if they speak one of the two formats, stream
their replies (server-sent events), and take the key as `Authorization: Bearer <key>` or need none.

Ollama gives a model 4k tokens of context by default on machines with under 24 GB of video memory.
That is less than a long document plus the assistant's instructions, so the model misses part of
the text. Raise it with the context length slider in the Ollama app's settings, or start the server
with `OLLAMA_CONTEXT_LENGTH=32768 ollama serve`.

**The model must support tools.** The assistant reads, searches and suggests edits by calling tools:
functions the app offers the model (also called function calling). Every request offers them, so
with a model that can't use tools every question fails, plain ones included. In Ollama,
`ollama show <model>` lists `tools` under Capabilities if it can. Test connection sends a one-line
question along with the tools and shows the reply or the error, so such a model fails there rather
than in the middle of a chat.

The fields:

- **Base URL**: where the server's API starts, usually ending in `/v1`. Blank means
  `https://api.openai.com/v1`.
- **Model**: the model's name as the server knows it. The pane asks for one until it's set.
- **Request format**: responses (the default: OpenAI's Responses API, `<base URL>/responses`) or
  chat completions (`<base URL>/chat/completions`), the older format every OpenAI-compatible server
  understands. If Test connection says 404 Not Found, try the other one. In `settings.toml` it is
  `request_format = "responses"` or `"chat_completions"`.
- **API key**: only if the server needs one. It is kept in the system's password store: a keyring
  such as gnome-keyring or KeePassXC on Linux, the Keychain on macOS, Credential Manager on Windows.
  On Linux with no keyring running, it goes in `settings.toml` instead, readable only by you. The
  comment after the field says which. Clearing the field deletes the key.

**What it does.** Ask about the text in the box at the bottom of the pane. The assistant can read
the document and the selection, search the text, count words and tokens, and suggest edits. It never
changes the text itself. Each suggestion shows in the text: the words it takes out on red and struck
through, the words it puts in on green just after them. You decide in the chat, where each one shows
the line it's on and the reason, with `reject`; below them, `accept` takes them all together
(Ctrl+Z takes them back) and `reject all` drops them. From anywhere, Ctrl+Enter accepts them all,
Ctrl+Backspace rejects one (the suggestion the cursor is on, or else the first one) and
Ctrl+Shift+Backspace rejects them all. Your next question tells the assistant which you accepted and rejected,
so after rejecting one you can just ask for something different. A message sent while
suggestions wait is taken as being about them ("shorter", "use we"): the assistant replaces the
suggestion with a new one, or takes it back, and when several wait, "this" means the one the
cursor is on, else the newest. It
works on scripts and config files as well as prose: it's told what kind of file is open, a
suggestion covers only the lines or words that change (not the text around them the model copied), and in a
JSON, YAML, TOML, INI or shell file it's told when an edit would make the file invalid, so it can
correct it. You can keep typing elsewhere meanwhile. Enter sends your question; while it answers, `stop` appears
beside the prompt. `new chat` starts over and rejects the suggestions still waiting. Closing the
window forgets the conversation.

**What it sees.** Only this window's document. Each question sends the server the file's name, the
text (about the first 48 KB; the model can read the rest a few lines at a time), its size, and the
selection, or the cursor's line when nothing is selected. Every request also resends the
conversation so far, including whatever its tools read. It sees no other files or windows. The
`#` lines at the top of the pane say what it sees and what you have selected. In a read-only window it
can answer but not suggest edits.

## Settings

Ctrl+, opens Settings in place of the text; Esc or its close button goes back. It is laid out like
`settings.toml`: one setting a line under its key name, the current value coloured and the other
choices dimmed (click one to pick it, or − and + to change a number), with a comment after.
Changes apply at once and are saved to `settings.toml`, whose path the status bar shows meanwhile.

| Section | Settings, by key (default) |
|---|---|
| appearance | `theme`: dark (default), light or system. `font_size` (14). `reading_mode`: full width (default) or comfort, which caps lines at 80 characters (adjustable) |
| editor | `tab_spaces`: Tab inserts 4 spaces (YAML files use their own step, 2 if new). `word_wrap` (on). `line_numbers` left of the text (off; Ctrl+Shift+L). `show_whitespace`: mark tabs and spaces and show file line endings (off). `colour_markup`: colour for XML tags and `{{macros}}` (on). `scratch_syntax`: `markdown` or `plain`, the rules scratch follows (markdown). `show_line_col`: line and column in the status bar (off) |
| saving | `autosave_delay_ms`: pause in typing before an autosave (500). [File history](#recover-an-earlier-save) is a per-file choice (off) stored separately from `settings.toml`. |
| assistant | `base_url` (`https://api.openai.com/v1`). `model` (none: the pane asks for one). `request_format` (responses). `api_key` (none; kept in the system keyring when there is one, see above). Test connection |
| window | `window_controls`, the minimise, maximise and close buttons: auto (default) hides them under a tiling window manager (Hyprland, Sway, i3, niri, river) and shows them elsewhere; or show, or hide. Not on macOS, which keeps its own |
| shortcuts | Every keyboard shortcut, written the way your OS writes them (⌘ on macOS). Only a reference for now: they can't be changed |

The sections are only how the panel groups the settings; `settings.toml` itself doesn't use them.

`settings.toml` can be edited by hand too (click its path in the status bar while Settings is open
to open it in the window), and open windows pick up the change within a second. To
get a file listing every key, change any setting in the panel once. A missing key takes its default
and an unknown one is ignored. A value Dovetail can't read takes its default and the status bar
shows "Settings problem" (hover for which key). Until you fix the file, changes in the panel still
apply but aren't saved, so your hand edits are never overwritten.

## Working on the code

This needs the same tools as [Install](#install).

```sh
cargo run                                   # build (debug) and open scratch
cargo run -- notes.txt                      # open a file (everything after -- goes to the app)
cargo test                                  # run every test
cargo clippy --all-targets -- -D warnings   # the linter; any warning fails, as in CI
cargo fmt --check                           # what CI checks; cargo fmt fixes it
cargo build --release                       # the optimised binary, in target/release/
```

Set `DOVETAIL_HOME` to a folder to keep a run's settings, scratch and recent files there instead of
in your real ones, for example `DOVETAIL_HOME=/tmp/dovetail-test cargo run`. The API key is the
exception: it still lives in the system keyring, so setting or clearing it in such a run changes
your real one.

CI ([.github/workflows/ci.yml](../.github/workflows/ci.yml)) builds, tests and runs clippy (warnings
fail) on Linux, macOS and Windows for every push and pull request, and checks formatting.

Before changing code, read [CLAUDE.md](../CLAUDE.md) (the rules for working on it) and the part of
[docs/spec.md](spec.md) (the full design) that covers your change.
