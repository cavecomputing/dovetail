//! The tools the assistant can call, and running them against a `Snapshot` of the open document.
//! Every tool only reads; `propose_edit` records a suggestion for the user to accept or reject,
//! and `withdraw_edit` takes a waiting one back. During a rewrite `get_original` and
//! `get_changes` read the original the draft started from.
//! Results are plain text or JSON, written for the model.

use std::ops::Range;

use serde_json::{Value, json};

use crate::ai::client::ToolCall;
use crate::ai::context::Snapshot;
use crate::core::counts::Counts;
use crate::core::review::clashes;
use crate::core::rewrite::Changes;
use crate::core::text_model::position;

/// The most text one result hands back (about 12,000 tokens). Longer texts are read by lines.
const MAX_RESULT_TEXT: usize = 48_000;
/// The most changes `get_changes` lists on each side.
const MAX_CHANGES: usize = 50;
/// The longest changed text `get_changes` shows, in characters.
const MAX_CHANGE_CHARS: usize = 200;
/// The most lines `find_text` lists.
const MAX_MATCHES: usize = 50;
/// The longest line `find_text` shows, in characters.
const MAX_LINE_CHARS: usize = 400;
/// What `propose_edit` answers when the suggestion is shown.
const SUGGESTED: &str = "Suggested. The user sees it in the document and will accept or reject it.";

/// What the rewrite tools answer when the user isn't rewriting.
const NOT_REWRITING: &str = "The user isn't rewriting, so there is no original.";

/// What `withdraw_edit` answers when the suggestion is taken back.
const WITHDRAWN: &str = "Withdrawn.";

/// A tool the model may call, with a JSON schema of its arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: Value,
}

/// An edit the model proposed: replace `find` with `replace`. It is shown in the document until
/// the user accepts or rejects it, and never enters the document's text before that.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    /// Where `find` starts in the snapshot's text, in bytes.
    pub at: usize,
    /// The text it replaces; empty to add `replace` at `at`, the end of the text.
    pub find: String,
    pub replace: String,
    /// The model's reason, for the suggestion card.
    pub why: String,
}

impl Suggestion {
    /// The bytes of the snapshot's text it replaces.
    pub fn range(&self) -> Range<usize> {
        self.at..self.at + self.find.len()
    }
}

/// What a tool asks the editor to do: show a suggestion, and take these waiting ones away first.
#[derive(Debug, Default, PartialEq)]
pub struct Edit {
    pub suggestion: Option<Suggestion>,
    /// The ids (`Waiting::id`) of the waiting suggestions to remove.
    pub withdrawn: Vec<u64>,
}

/// The tools on offer.
pub fn catalogue() -> Vec<Tool> {
    let line_range = json!({
        "start_line": { "type": "integer", "description": "First line to read, counting from 1." },
        "end_line": { "type": "integer", "description": "Last line to read, included." },
    });
    let edit_arguments = json!({
        "find": {
            "type": "string",
            "description": "Text copied exactly from the document, long enough to occur only \
                once. Empty to add the new text at the end of the document.",
        },
        "replace": { "type": "string", "description": "The new text to put in its place." },
        "why": { "type": "string", "description": "One short sentence on why, shown to the user." },
    });
    vec![
        Tool {
            name: "get_document",
            description: "Read the document. Returns the whole text, or the lines asked for. A \
                long document comes back in parts: ask for the rest with start_line and \
                end_line.",
            parameters: json!({ "type": "object", "properties": line_range }),
        },
        Tool {
            name: "get_selection",
            description: "Read the text the user has selected, with its line numbers.",
            parameters: json!({ "type": "object", "properties": {} }),
        },
        Tool {
            name: "get_original",
            description: "While the user is rewriting, read the original text their document is a \
                draft of. Returns the whole original, or the lines asked for, as get_document does.",
            parameters: json!({ "type": "object", "properties": line_range }),
        },
        Tool {
            name: "get_changes",
            description: "While the user is rewriting, list what the draft changes from the \
                original: the words taken out of the original and the words put into the draft, \
                each with its line number.",
            parameters: json!({ "type": "object", "properties": {} }),
        },
        Tool {
            name: "find_text",
            description: "Find every line of the document containing some text, ignoring upper \
                and lower case. Returns each line's number and exact text.",
            parameters: json!({
                "type": "object",
                "properties": { "text": { "type": "string", "description": "What to look for." } },
                "required": ["text"],
            }),
        },
        Tool {
            name: "count_tokens",
            description: "Count the words and tokens (an estimate: about four bytes a token) of \
                some text, or of the whole document when no text is given.",
            parameters: json!({
                "type": "object",
                "properties": { "text": { "type": "string", "description": "The text to count." } },
            }),
        },
        Tool {
            name: "propose_edit",
            description: "Suggest replacing text in the document, or adding text at its end. The \
                user sees it marked in the document and accepts or rejects it; nothing changes until they \
                accept. Use one call per passage. Over text that a waiting suggestion already \
                changes, it replaces that suggestion.",
            parameters: json!({
                "type": "object",
                "properties": edit_arguments,
                "required": ["find", "replace", "why"],
            }),
        },
        Tool {
            name: "withdraw_edit",
            description: "Take back a suggestion still waiting for the user, by the number the \
                note lists it under. To change one instead, call propose_edit again.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "number": { "type": "integer", "description": "The waiting suggestion's number." },
                },
                "required": ["number"],
            }),
        },
    ]
}

/// Runs `call` against `snapshot` and returns what to send back to the model, plus what the
/// editor should do (a new suggestion from a successful `propose_edit`, waiting ones to remove).
pub fn run(call: &ToolCall, snapshot: &Snapshot) -> (String, Edit) {
    let arguments = match call.arguments.trim() {
        "" => json!({}),
        text => match serde_json::from_str::<Value>(text) {
            Ok(arguments) if arguments.is_object() => arguments,
            _ => {
                return (
                    "The arguments weren't a JSON object.".to_string(),
                    Edit::default(),
                );
            }
        },
    };
    let text = &snapshot.text;
    let output = match call.name.as_str() {
        "get_document" => read_lines(text, &arguments),
        "get_selection" => selection(snapshot),
        "get_original" => match &snapshot.original {
            Some(original) => read_lines(original, &arguments),
            None => NOT_REWRITING.to_string(),
        },
        "get_changes" => match &snapshot.original {
            Some(original) => draft_changes(original, text, &snapshot.changes),
            None => NOT_REWRITING.to_string(),
        },
        "find_text" => find_text(text, arguments["text"].as_str().unwrap_or("")),
        "count_tokens" => count(arguments["text"].as_str().unwrap_or(text)).to_string(),
        "propose_edit" => return propose_edit(snapshot, &arguments),
        "withdraw_edit" => return withdraw_edit(snapshot, &arguments),
        name => format!("There is no tool called {name} here."),
    };
    (output, Edit::default())
}

/// What the chat shows for a tool call that gave back `output`, such as "Searched for "warm"".
pub fn describe(call: &ToolCall, output: &str) -> String {
    let arguments: Value = serde_json::from_str(&call.arguments).unwrap_or(Value::Null);
    match call.name.as_str() {
        "get_document" => "Read the document".to_string(),
        "get_selection" => "Read the selection".to_string(),
        "get_original" => "Read the original".to_string(),
        "get_changes" => "Compared the draft with the original".to_string(),
        "find_text" => format!(
            "Searched for \"{}\"",
            arguments["text"].as_str().unwrap_or("")
        ),
        "count_tokens" => "Counted tokens".to_string(),
        "propose_edit" if output.starts_with(SUGGESTED) => "Suggested an edit".to_string(),
        "propose_edit" => "Couldn't suggest an edit".to_string(),
        "withdraw_edit" if output.starts_with(WITHDRAWN) => "Withdrew an edit".to_string(),
        "withdraw_edit" => "Couldn't withdraw an edit".to_string(),
        name => format!("Used {name}"),
    }
}

/// A whole number from the model, which sometimes writes 3 as 3.0 or "3".
fn number(value: &Value) -> Option<u32> {
    let number = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => text.trim().parse().ok()?,
        _ => return None,
    };
    (number >= 0.0 && number <= u32::MAX as f64).then_some(number as u32)
}

/// `text`, or the lines `start_line..=end_line` of it, cut to fit one result with a note saying
/// how to read on.
pub fn read_lines(text: &str, arguments: &Value) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let start = number(&arguments["start_line"]);
    let end = number(&arguments["end_line"]);
    if start.is_none() && end.is_none() && text.len() <= MAX_RESULT_TEXT {
        return match text.is_empty() {
            true => "(The text is empty.)".to_string(),
            false => text.to_string(),
        };
    }
    let first = start.unwrap_or(1).max(1) as usize;
    let last = (end.map_or(lines.len(), |end| end as usize)).min(lines.len());
    if first > last {
        return format!("There are {} lines; nothing in that range.", lines.len());
    }
    // Always at least one line (cut short if it alone is too long), then as many more as fit.
    let mut shown = fitted(lines[first - 1]).to_string();
    let mut upto = first;
    for line in &lines[first..last] {
        if shown.len() + 1 + line.len() > MAX_RESULT_TEXT {
            break;
        }
        shown.push('\n');
        shown.push_str(line);
        upto += 1;
    }
    let mut result = format!("[Lines {first}-{upto} of {}]\n{shown}", lines.len());
    if shown.len() < lines[first - 1].len() {
        result.push_str(&format!(
            "\n[Line {first} is cut short: it is too long for one result.]"
        ));
    }
    if upto < last {
        result.push_str(&format!(
            "\n[More follows: ask for start_line {} to read on.]",
            upto + 1
        ));
    }
    result
}

/// The first `MAX_RESULT_TEXT` bytes of `text`, or less to end on a whole character.
fn fitted(text: &str) -> &str {
    &text[..text.floor_char_boundary(MAX_RESULT_TEXT)]
}

/// `text` cut to `chars` characters, with "…" when it was longer.
pub fn shorten(text: &str, chars: usize) -> String {
    let mut short: String = text.chars().take(chars).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    short
}

/// What `draft` changes from `original` (`found`, the comparison the split lights), one line each
/// for the text taken out of the original and the text put into the draft, with the line it is on.
/// Each change shows the whole words it touches, since the comparison goes down to letters.
fn draft_changes(original: &str, draft: &str, found: &Changes) -> String {
    if found.removed.is_empty() && found.added.is_empty() {
        return match original == draft {
            true => "The draft is the same as the original.".to_string(),
            false => "The comparison isn't ready yet. Try again in a moment.".to_string(),
        };
    }
    let list = |label: &str, text: &str, ranges: &[Range<usize>]| {
        // Letters changed in one word widen to the same word: list it once.
        let mut words: Vec<Range<usize>> = Vec::new();
        for range in ranges
            .iter()
            .filter(|range| text.get((*range).clone()).is_some())
        {
            let word = whole_words(text, range);
            match words.last_mut() {
                Some(last) if word.start <= last.end => last.end = last.end.max(word.end),
                _ => words.push(word),
            }
        }
        let mut lines: Vec<String> = words
            .iter()
            .take(MAX_CHANGES)
            .map(|range| {
                let line = position(text, range.start).0 + 1;
                let shown = shorten(&text[range.clone()], MAX_CHANGE_CHARS);
                format!("{label} (line {line}): {shown:?}")
            })
            .collect();
        if words.len() > MAX_CHANGES {
            lines.push(format!("…and {} more", words.len() - MAX_CHANGES));
        }
        lines
    };
    let mut lines = list("Removed from the original", original, &found.removed);
    lines.extend(list("Added in the draft", draft, &found.added));
    lines.join("\n")
}

/// `range` of `text` widened to the whole words at its ends: "c" in "cold" becomes "cold". An end
/// that is a space already is a word's edge, and stays.
fn whole_words(text: &str, range: &Range<usize>) -> Range<usize> {
    let inside = &text[range.clone()];
    let not_space = |c: char| !c.is_whitespace();
    let start = match inside.starts_with(char::is_whitespace) {
        true => range.start,
        false => text[..range.start].trim_end_matches(not_space).len(),
    };
    let end = match inside.ends_with(char::is_whitespace) {
        true => range.end,
        false => text.len() - text[range.end..].trim_start_matches(not_space).len(),
    };
    start..end
}

fn selection(snapshot: &Snapshot) -> String {
    let text = &snapshot.text;
    let range = snapshot.selection.clone().unwrap_or(0..0);
    match text.get(range.clone()) {
        Some(selected) if !selected.is_empty() => {
            let first = position(text, range.start).0 + 1;
            let last = position(text, range.end).0 + 1;
            let shown = fitted(selected);
            let mut result = format!("[Selected, lines {first}-{last}]\n{shown}");
            if shown.len() < selected.len() {
                result.push_str("\n[The selection is cut short: read the rest with get_document.]");
            }
            result
        }
        _ => "Nothing is selected.".to_string(),
    }
}

/// Every line holding `query` (ignoring case), with its number and exact text.
fn find_text(text: &str, query: &str) -> String {
    if query.is_empty() {
        return "Say what text to find.".to_string();
    }
    // Lowercasing can change byte lengths but never adds or removes a line break, so counting
    // breaks in the lowercased text still gives the right line.
    let lowered = text.to_lowercase();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut matches: Vec<Value> = Vec::new();
    let mut total = 0;
    // The line of the last match, counted on from the last match rather than from the start.
    let mut line = 1;
    let mut counted_to = 0;
    let mut last_line = 0;
    for (at, _) in lowered.match_indices(&query.to_lowercase()) {
        total += 1;
        if matches.len() == MAX_MATCHES {
            continue;
        }
        line += lowered[counted_to..at].matches('\n').count();
        counted_to = at;
        if line == last_line {
            continue;
        }
        last_line = line;
        let shown = shorten(lines[line - 1], MAX_LINE_CHARS);
        matches.push(json!({ "line": line, "text": shown }));
    }
    if total == 0 {
        return format!("No matches for \"{query}\".");
    }
    json!({ "matches": total, "lines": matches }).to_string()
}

/// Words and (estimated) tokens.
fn count(text: &str) -> Value {
    let counts = Counts::of(text);
    json!({ "words": counts.words, "tokens": counts.tokens })
}

/// `find` and `replace` without what both have at their start and end, and how many bytes were
/// left off the start. A model often copies a line or a few around what it changes; the
/// suggestion, and the red and green the editor shows, is only what really changes: whole lines,
/// or within one line whole words.
fn changed_part<'a>(find: &'a str, replace: &'a str) -> (usize, &'a str, &'a str) {
    let (head, find, replace) = trim_shared(find, replace, false);
    let one_line = |part: &str| !part.trim_end_matches('\n').contains('\n');
    if !(one_line(find) && one_line(replace)) {
        return (head, find, replace);
    }
    let (more, find, replace) = trim_shared(find, replace, true);
    (head + more, find, replace)
}

/// `find` and `replace` without the pieces at their start and end that both have: whole lines,
/// or with `words` whole words (each with the spaces or line break after it).
fn trim_shared<'a>(find: &'a str, replace: &'a str, words: bool) -> (usize, &'a str, &'a str) {
    let pieces = |text: &'a str| -> Vec<&'a str> {
        match words {
            true => text.split_inclusive(char::is_whitespace).collect(),
            false => text.split_inclusive('\n').collect(),
        }
    };
    let (old, new) = (pieces(find), pieces(replace));
    let first = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let last = old[first..]
        .iter()
        .rev()
        .zip(new[first..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let length = |pieces: &[&str]| pieces.iter().map(|piece| piece.len()).sum::<usize>();
    let head = length(&old[..first]);
    let find_end = find.len() - length(&old[old.len() - last..]);
    let replace_end = replace.len() - length(&new[new.len() - last..]);
    (head, &find[head..find_end], &replace[head..replace_end])
}

fn propose_edit(snapshot: &Snapshot, arguments: &Value) -> (String, Edit) {
    let refuse = |reason: String| (reason, Edit::default());
    let text = &snapshot.text;
    let find = arguments["find"].as_str().unwrap_or("");
    let replace = arguments["replace"].as_str().unwrap_or("");
    if snapshot.read_only {
        let reason = "This window is read-only, so describe the change in words instead.";
        return refuse(reason.to_string());
    }
    if find == replace {
        return refuse("replace is the same as find, so that changes nothing.".to_string());
    }
    let found: Vec<usize> = match find.is_empty() {
        // An empty find adds the new text at the end.
        true => vec![text.len()],
        false => text.match_indices(find).map(|(at, _)| at).collect(),
    };
    let at = match found.as_slice() {
        [] => {
            return refuse(
                "Not found. find must match the document exactly, including spaces, line \
                 breaks and punctuation. Read it with get_document or find_text and copy the \
                 text."
                    .to_string(),
            );
        }
        [at] => *at,
        _ => {
            return refuse(format!(
                "That text occurs {} times. Include more of the text around it so it occurs once.",
                found.len()
            ));
        }
    };
    // The suggestion covers only the lines or words that change, so the document shows just
    // those; the validity check below looks at the whole edit, which is the same.
    let (skipped, find_part, replace_part) = changed_part(find, replace);
    let range = at + skipped..at + skipped + find_part.len();
    if snapshot.proposed.iter().any(|other| clashes(other, &range)) {
        return refuse(
            "That overlaps another suggestion you just made. Change different text.".to_string(),
        );
    }
    // A suggestion over text that one still waiting for the user changes replaces it.
    let replaced: Vec<u64> = snapshot
        .waiting
        .iter()
        .filter(|other| clashes(&other.range, &range))
        .map(|other| other.id)
        .collect();
    let suggestion = Suggestion {
        at: range.start,
        find: find_part.to_string(),
        replace: replace_part.to_string(),
        why: arguments["why"].as_str().unwrap_or("").to_string(),
    };
    // In a file the editor checks (JSON, YAML, TOML, INI, a shell script) that is valid now, say
    // if the edit alone would break it. It still shows: another edit may complete it.
    let syntax = snapshot.syntax();
    let mut edited = text.clone();
    edited.replace_range(range, replace_part);
    let broken = match syntax.problem(text) {
        None => syntax.problem(&edited),
        Some(_) => None,
    };
    let mut output = match broken {
        None => SUGGESTED.to_string(),
        Some(problem) => format!(
            "{SUGGESTED} But on its own it would leave the file invalid: {problem}. If no other \
             edit of yours fixes that, suggest a corrected one."
        ),
    };
    if !replaced.is_empty() {
        output.push_str(" It replaces the suggestion that was waiting there.");
    }
    let edit = Edit {
        suggestion: Some(suggestion),
        withdrawn: replaced,
    };
    (output, edit)
}

/// Takes back the waiting suggestion the model names by number.
fn withdraw_edit(snapshot: &Snapshot, arguments: &Value) -> (String, Edit) {
    let id = number(&arguments["number"]).map(u64::from);
    match snapshot
        .waiting
        .iter()
        .find(|waiting| Some(waiting.id) == id)
    {
        Some(waiting) => {
            let edit = Edit {
                suggestion: None,
                withdrawn: vec![waiting.id],
            };
            (WITHDRAWN.to_string(), edit)
        }
        None => {
            let reason = "No suggestion with that number is waiting. The note lists them.";
            (reason.to_string(), Edit::default())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::context::tests::scratch;
    use crate::ai::context::{DocKind, Waiting};

    fn call(name: &str, arguments: Value) -> ToolCall {
        ToolCall {
            call_id: "call_1".to_string(),
            name: name.to_string(),
            arguments: arguments.to_string(),
            extra: Value::Null,
        }
    }

    fn output(snapshot: &Snapshot, name: &str, arguments: Value) -> String {
        run(&call(name, arguments), snapshot).0
    }

    fn as_json(text: &str) -> Value {
        serde_json::from_str(text).unwrap_or_else(|_| panic!("not JSON: {text}"))
    }

    #[test]
    fn the_tools_on_offer() {
        let names: Vec<&str> = catalogue().iter().map(|tool| tool.name).collect();
        assert_eq!(
            names,
            [
                "get_document",
                "get_selection",
                "get_original",
                "get_changes",
                "find_text",
                "count_tokens",
                "propose_edit",
                "withdraw_edit"
            ]
        );
        // A tool that isn't there is refused in words.
        assert_eq!(
            output(&scratch(""), "mystery", json!({})),
            "There is no tool called mystery here."
        );
    }

    #[test]
    fn get_document_reads_all_or_some_lines() {
        let snapshot = scratch("one\ntwo\nthree\nfour");
        assert_eq!(
            output(&snapshot, "get_document", json!({})),
            "one\ntwo\nthree\nfour"
        );
        assert_eq!(
            output(
                &snapshot,
                "get_document",
                json!({ "start_line": 2, "end_line": "3" })
            ),
            "[Lines 2-3 of 4]\ntwo\nthree"
        );
        assert_eq!(
            output(&snapshot, "get_document", json!({ "start_line": 9 })),
            "There are 4 lines; nothing in that range."
        );
        assert_eq!(
            output(&scratch(""), "get_document", json!({})),
            "(The text is empty.)"
        );

        // A long document comes back in parts.
        let line = "x".repeat(999);
        let long = vec![line.as_str(); 100].join("\n");
        let first = output(&scratch(&long), "get_document", json!({}));
        assert!(first.starts_with("[Lines 1-48 of 100]\n"));
        assert!(first.ends_with("[More follows: ask for start_line 49 to read on.]"));
        assert!(first.len() < MAX_RESULT_TEXT + 200);

        // So does one very long line, cut on a character boundary.
        let line = "ü".repeat(30_000);
        let cut = output(
            &scratch(&format!("{line}\nnext")),
            "get_document",
            json!({}),
        );
        assert!(cut.starts_with("[Lines 1-1 of 2]\nüü"));
        assert!(cut.ends_with(
            "ü\n[Line 1 is cut short: it is too long for one result.]\n[More follows: ask for \
             start_line 2 to read on.]"
        ));
        assert!(cut.len() < MAX_RESULT_TEXT + 200);
    }

    #[test]
    fn get_selection_gives_the_text_and_its_lines() {
        let mut snapshot = scratch("alpha\nbeta gamma\ndelta");
        assert_eq!(
            output(&snapshot, "get_selection", json!({})),
            "Nothing is selected."
        );
        snapshot.selection = Some(6..10);
        assert_eq!(
            output(&snapshot, "get_selection", json!({})),
            "[Selected, lines 2-2]\nbeta"
        );
        // A huge selection is cut to one result's size.
        let mut all = scratch(&"word ".repeat(20_000));
        all.selection = Some(0..all.text.len());
        let cut = output(&all, "get_selection", json!({}));
        assert!(cut.ends_with("[The selection is cut short: read the rest with get_document.]"));
        assert!(cut.len() < MAX_RESULT_TEXT + 200);
    }

    #[test]
    fn find_text_lists_lines_ignoring_case_and_unicode() {
        let snapshot = scratch("Ünïcode WARM start\nnothing\nwarm and warm\nİstanbul is warm");
        let found = as_json(&output(&snapshot, "find_text", json!({ "text": "warm" })));
        assert_eq!(found["matches"], 4);
        assert_eq!(
            found["lines"],
            json!([
                { "line": 1, "text": "Ünïcode WARM start" },
                { "line": 3, "text": "warm and warm" },
                { "line": 4, "text": "İstanbul is warm" },
            ])
        );
        let found = as_json(&output(&snapshot, "find_text", json!({ "text": "üNÏ" })));
        assert_eq!(found["lines"][0]["line"], 1);
        assert_eq!(
            output(&snapshot, "find_text", json!({ "text": "cold" })),
            "No matches for \"cold\"."
        );
        assert_eq!(
            output(&snapshot, "find_text", json!({})),
            "Say what text to find."
        );

        // Past the most lines listed, matches are only counted.
        let many = "a b\n".repeat(80);
        let found = as_json(&output(
            &scratch(&many),
            "find_text",
            json!({ "text": "a" }),
        ));
        assert_eq!(found["matches"], 80);
        assert_eq!(found["lines"].as_array().unwrap().len(), MAX_MATCHES);
        assert_eq!(found["lines"][49]["line"], 50);
    }

    #[test]
    fn count_tokens_counts_given_text_or_the_document() {
        let snapshot = scratch("one two three");
        let whole = as_json(&output(&snapshot, "count_tokens", json!({})));
        assert_eq!(whole["words"], 3);
        assert!(whole["tokens"].as_u64().unwrap() >= 3);
        let part = as_json(&output(&snapshot, "count_tokens", json!({ "text": "one" })));
        assert_eq!(part, json!({ "words": 1, "tokens": 1 }));
    }

    #[test]
    fn propose_edit_records_a_suggestion_only_for_exact_unique_text() {
        let mut snapshot = scratch("Keep it warm. Keep it short, ünïcode.");
        let (said, Edit { suggestion, .. }) = run(
            &call(
                "propose_edit",
                json!({ "find": "short, ünïcode", "replace": "brief", "why": "Tighter." }),
            ),
            &snapshot,
        );
        assert_eq!(said, SUGGESTED);
        let suggestion = suggestion.unwrap();
        assert_eq!(suggestion.at, snapshot.text.find("short").unwrap());
        assert_eq!(
            (suggestion.replace.as_str(), suggestion.why.as_str()),
            ("brief", "Tighter.")
        );

        let refused = |arguments: Value, snapshot: &Snapshot| {
            let (said, Edit { suggestion, .. }) = run(&call("propose_edit", arguments), snapshot);
            assert!(suggestion.is_none());
            said
        };
        assert!(
            refused(json!({ "find": "cold", "replace": "x" }), &snapshot).starts_with("Not found.")
        );
        assert!(
            refused(json!({ "find": "Keep it", "replace": "x" }), &snapshot)
                .contains("occurs 2 times")
        );
        assert!(
            refused(json!({ "find": "warm", "replace": "warm" }), &snapshot)
                .contains("changes nothing")
        );
        assert!(refused(json!({}), &snapshot).contains("changes nothing"));
        snapshot.proposed.push(suggestion.range());
        let overlapping = json!({ "find": "it short", "replace": "x" });
        assert!(refused(overlapping, &snapshot).contains("overlaps"));
        // Next to a waiting suggestion is fine.
        let beside = json!({ "find": "Keep it warm.", "replace": "Stay warm." });
        assert!(
            run(&call("propose_edit", beside), &snapshot)
                .1
                .suggestion
                .is_some()
        );

        let broken = ToolCall {
            arguments: "{not json".to_string(),
            ..call("propose_edit", json!({}))
        };
        assert_eq!(
            run(&broken, &snapshot).0,
            "The arguments weren't a JSON object."
        );

        // A read-only window can't take suggestions, and the model hears so.
        snapshot.read_only = true;
        let said = refused(
            json!({ "find": "Keep it warm.", "replace": "x" }),
            &snapshot,
        );
        assert!(said.starts_with("This window is read-only"));
    }

    #[test]
    fn the_original_and_its_changes_are_there_only_while_rewriting() {
        let mut snapshot = scratch("Stay bold today.\nKeep it walking.");
        for name in ["get_original", "get_changes"] {
            assert!(output(&snapshot, name, json!({})).starts_with("The user isn't rewriting"));
        }
        let original = "Stay cold today.\nKeep it running.";
        snapshot.original = Some(original.to_string());
        assert_eq!(output(&snapshot, "get_original", json!({})), original);
        assert!(
            output(&snapshot, "get_original", json!({ "start_line": 2 }))
                .starts_with("[Lines 2-2 of 2]\nKeep it running.")
        );
        assert!(
            output(&snapshot, "get_changes", json!({})).contains("isn't ready"),
            "the split hasn't compared them yet"
        );
        // The comparison goes down to letters ("c" for "b"); the list shows whole words.
        snapshot.changes = crate::core::rewrite::changes(original, &snapshot.text);
        assert_eq!(
            output(&snapshot, "get_changes", json!({})),
            "Removed from the original (line 1): \"cold\"\n\
             Removed from the original (line 2): \"running.\"\n\
             Added in the draft (line 1): \"bold\"\n\
             Added in the draft (line 2): \"walking.\""
        );
        snapshot.original = Some(snapshot.text.clone());
        snapshot.changes = Changes::default();
        assert_eq!(
            output(&snapshot, "get_changes", json!({})),
            "The draft is the same as the original."
        );
    }

    #[test]
    fn a_change_widens_to_the_words_it_touches() {
        let text = "Keep it running, please.";
        let at = |part: &str| {
            let start = text.find(part).unwrap();
            start..start + part.len()
        };
        let word = |range| &text[whole_words(text, &range)];
        assert_eq!(word(at("unn")), "running,");
        assert_eq!(word(at(" it")), " it", "a space is already an edge");
        assert_eq!(word(at("Keep")), "Keep");
        assert_eq!(word(at("ase.")), "please.");
    }

    #[test]
    fn a_suggestion_over_a_waiting_one_replaces_it() {
        let mut snapshot = scratch("Keep it cold. Keep it short.");
        let at = snapshot.text.find("cold").unwrap();
        snapshot.waiting.push(Waiting {
            id: 7,
            range: at..at + 4,
            replace: "warm".to_string(),
        });
        let edit = |find: &str, replace: &str| {
            let arguments = json!({ "find": find, "replace": replace, "why": "x" });
            run(&call("propose_edit", arguments), &snapshot)
        };
        let (said, revised) = edit("Keep it cold.", "Stay hot.");
        assert!(
            said.starts_with(SUGGESTED) && said.contains("replaces"),
            "{said}"
        );
        assert_eq!(revised.withdrawn, [7]);
        assert_eq!(revised.suggestion.unwrap().replace, "Stay hot.");
        // Elsewhere in the text, the waiting one stays.
        let (said, other) = edit("short", "long");
        assert_eq!(said, SUGGESTED);
        assert!(other.withdrawn.is_empty());
    }

    #[test]
    fn withdraw_edit_takes_back_a_waiting_suggestion_by_number() {
        let mut snapshot = scratch("Stay cold.");
        snapshot.waiting.push(Waiting {
            id: 3,
            range: 5..9,
            replace: "warm".to_string(),
        });
        let withdraw = |number: Value| {
            run(
                &call("withdraw_edit", json!({ "number": number })),
                &snapshot,
            )
        };
        let (said, edit) = withdraw(json!(3));
        assert_eq!(said, WITHDRAWN);
        assert_eq!(edit.withdrawn, [3]);
        assert_eq!(
            withdraw(json!("3.0")).1.withdrawn,
            [3],
            "tolerates 3.0 written as text"
        );
        let (said, edit) = withdraw(json!(4));
        assert!(said.starts_with("No suggestion with that number"), "{said}");
        assert_eq!(edit, Edit::default());
        assert_eq!(
            describe(&call("withdraw_edit", json!({})), WITHDRAWN),
            "Withdrew an edit"
        );
    }

    #[test]
    fn a_suggestion_covers_only_the_lines_that_change() {
        let yaml = "web:\n  image: nginx\n  restart: always\n";
        let arguments = json!({
            "find": "  image: nginx\n  restart: always\n",
            "replace": "  image: nginx\n  ports: [80]\n  restart: always\n",
            "why": "x",
        });
        let (_, Edit { suggestion, .. }) = run(&call("propose_edit", arguments), &scratch(yaml));
        let suggestion = suggestion.expect("suggested");
        assert_eq!(suggestion.at, yaml.find("  restart").unwrap());
        assert_eq!(suggestion.find, "");
        assert_eq!(suggestion.replace, "  ports: [80]\n");
        assert_eq!(changed_part("very big", "huge"), (0, "very big", "huge"));
        assert_eq!(changed_part("a\nb\nc", "a\nB\nc"), (2, "b\n", "B\n"));
        assert_eq!(changed_part("x\n", "x"), (0, "x\n", "x"));
        let (old, new) = ("The big red house.", "The big blue house.");
        assert_eq!(changed_part(old, new), (8, "red ", "blue "));
        let (old, new) = ("a\nb c\nd", "a\nb C\nd");
        assert_eq!(changed_part(old, new), (4, "c\n", "C\n"));
        assert_eq!(changed_part("a b", "a new b"), (2, "", "new "));
    }

    #[test]
    fn propose_edit_says_when_an_edit_would_break_a_checked_file() {
        let json = Snapshot {
            doc: DocKind::TextFile {
                name: "data.json".to_string(),
            },
            ..scratch("{\"a\": 1, \"b\": 2}")
        };
        let edit = |find: &str, replace: &str| {
            let arguments = json!({ "find": find, "replace": replace, "why": "x" });
            run(&call("propose_edit", arguments), &json)
        };
        let (output, Edit { suggestion, .. }) = edit("\"b\": 2", "\"b\": 3");
        assert_eq!(output, SUGGESTED);
        assert!(suggestion.is_some());
        let (output, Edit { suggestion, .. }) = edit(", \"b\": 2", ", \"b\" 2");
        assert!(output.starts_with(SUGGESTED), "it still shows");
        assert!(
            output.contains("invalid: Invalid JSON at line 1"),
            "{output}"
        );
        assert!(suggestion.is_some());
        // Plain text has nothing to break.
        let (output, _) = run(
            &call(
                "propose_edit",
                json!({ "find": "{", "replace": "[", "why": "x" }),
            ),
            &scratch("{"),
        );
        assert_eq!(output, SUGGESTED);
    }

    #[test]
    fn propose_edit_with_an_empty_find_adds_text_at_the_end() {
        let (said, Edit { suggestion, .. }) = run(
            &call(
                "propose_edit",
                json!({ "find": "", "replace": "Dear Sam,", "why": "w" }),
            ),
            &scratch(""),
        );
        assert_eq!(said, SUGGESTED);
        assert_eq!(suggestion.unwrap().at, 0);
        let mut snapshot = scratch("Hi.");
        let add = json!({ "replace": "\nBye." });
        let suggestion = run(&call("propose_edit", add.clone()), &snapshot)
            .1
            .suggestion
            .unwrap();
        assert_eq!((suggestion.at, suggestion.find.as_str()), (3, ""));
        // A second addition at the end clashes with the first, as it would in the pane.
        snapshot.proposed.push(3..3);
        assert!(
            run(&call("propose_edit", add), &snapshot)
                .0
                .contains("overlaps")
        );
    }

    #[test]
    fn tool_calls_read_as_short_activity_lines() {
        assert_eq!(
            describe(&call("find_text", json!({ "text": "warm" })), ""),
            "Searched for \"warm\""
        );
        assert_eq!(describe(&call("mystery", json!({})), ""), "Used mystery");
        let edit = call("propose_edit", json!({}));
        assert_eq!(describe(&edit, SUGGESTED), "Suggested an edit");
        assert_eq!(describe(&edit, "Not found."), "Couldn't suggest an edit");
    }
}
