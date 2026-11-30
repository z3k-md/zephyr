//! Joining dictation chunks and turning spoken breaks into real ones.
//!
//! Parakeet already capitalizes and punctuates. This module only joins chunks,
//! replaces a spoken line or paragraph break, and decides whether a paste that
//! continues the previous dictation needs a leading space. Indexes stay on
//! char boundaries.

/// Joins two transcript chunks with a single space; no space after a trailing line break.
///
/// Both sides lose surrounding horizontal whitespace. A side that is empty after
/// that trim is dropped. Trailing newlines on `committed` stay, and then no space
/// is inserted.
pub(crate) fn join(committed: &str, next: &str) -> String {
    let committed = trim_chunk(committed);
    let next = trim_chunk(next);
    if committed.is_empty() {
        return next;
    }
    if next.is_empty() {
        return committed;
    }
    if committed.ends_with('\n') {
        let mut out = committed;
        out.push_str(&next);
        out
    } else {
        let mut out = committed;
        out.push(' ');
        out.push_str(&next);
        out
    }
}

/// Turns spoken "new line" and "new paragraph" into "\n" and "\n\n".
///
/// A whole-word phrase, or a run of them, counts only when it stands alone:
/// the text before is the start, `.,!?;:` or a line break, or the text after
/// is punctuation or the end. `newline` is the same command as `new line`.
/// Punctuation glued on after a command is dropped. The first letter after a
/// break is capitalized.
pub(crate) fn apply_spoken_commands(text: &str) -> String {
    let commands = command_spans(text);
    let active = active_runs(text, &commands);
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    let mut capitalize = false;
    for (command, on) in commands.iter().zip(&active) {
        if !on {
            continue;
        }
        debug_assert!(cursor <= command.start);
        if cursor < command.start {
            append_copied(&mut out, &text[cursor..command.start], &mut capitalize);
        }
        pop_trailing_horiz_ws(&mut out);
        out.push_str(command.breaks);
        capitalize = true;
        cursor = command.end + skip_attached(&text[command.end..]);
    }
    append_copied(&mut out, &text[cursor..], &mut capitalize);
    out
}

/// The text to paste. When `continues_previous`, starts with one space so it follows the last dictation.
///
/// Empty text, a leading line break, and punctuation that attaches left
/// (`.,!?;:)`) are returned unchanged.
pub(crate) fn for_paste(text: &str, continues_previous: bool) -> String {
    if !continues_previous || text.is_empty() {
        return text.to_string();
    }
    match text.chars().next() {
        Some(c) if is_line_break(c) || is_left_attaching(c) => text.to_string(),
        _ => {
            let mut out = String::with_capacity(text.len() + 1);
            out.push(' ');
            out.push_str(text);
            out
        }
    }
}

struct Command {
    start: usize,
    end: usize,
    breaks: &'static str,
}

fn command_spans(text: &str) -> Vec<Command> {
    let mut spans = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if let Some((len, breaks)) = match_phrase(&text[i..]) {
            let end = i + len;
            if is_whole_word(text, i, end) {
                spans.push(Command {
                    start: i,
                    end,
                    breaks,
                });
                i = end;
                continue;
            }
        }
        let Some(c) = text[i..].chars().next() else {
            break;
        };
        i += c.len_utf8();
    }
    spans
}

/// A run of commands separated only by space and attached punctuation is one
/// utterance. It stands alone when either side of the run is a boundary.
fn active_runs(text: &str, commands: &[Command]) -> Vec<bool> {
    let mut active = vec![false; commands.len()];
    let mut i = 0;
    while i < commands.len() {
        let mut end = i;
        while end + 1 < commands.len()
            && separator_gap(text, commands[end].end, commands[end + 1].start)
        {
            end += 1;
        }
        if boundary_before(text, commands[i].start) || boundary_after(text, commands[end].end) {
            for flag in &mut active[i..=end] {
                *flag = true;
            }
        }
        i = end + 1;
    }
    active
}

fn match_phrase(text: &str) -> Option<(usize, &'static str)> {
    if let Some(len) = match_words(text, "new", "paragraph") {
        return Some((len, "\n\n"));
    }
    if let Some(len) = match_words(text, "new", "line") {
        return Some((len, "\n"));
    }
    if let Some(len) = match_word(text, "newline") {
        return Some((len, "\n"));
    }
    None
}

fn match_words(text: &str, first: &str, second: &str) -> Option<usize> {
    let first_len = match_word(text, first)?;
    let ws = horiz_ws_len(&text[first_len..]);
    if ws == 0 {
        return None;
    }
    let second_at = first_len + ws;
    let second_len = match_word(&text[second_at..], second)?;
    Some(second_at + second_len)
}

fn match_word(text: &str, word: &str) -> Option<usize> {
    let mut len = 0;
    let mut chars = text.chars();
    for expected in word.chars() {
        let got = chars.next()?;
        if !got.eq_ignore_ascii_case(&expected) {
            return None;
        }
        len += got.len_utf8();
    }
    Some(len)
}

fn is_whole_word(text: &str, start: usize, end: usize) -> bool {
    !text[..start].chars().next_back().is_some_and(is_word_char)
        && !text[end..].chars().next().is_some_and(is_word_char)
}

fn boundary_before(text: &str, start: usize) -> bool {
    for c in text[..start].chars().rev() {
        if is_horiz_ws(c) {
            continue;
        }
        return is_line_break(c) || is_cmd_punct(c);
    }
    true
}

fn boundary_after(text: &str, end: usize) -> bool {
    for c in text[end..].chars() {
        if is_horiz_ws(c) {
            continue;
        }
        return is_line_break(c) || is_cmd_punct(c);
    }
    true
}

fn separator_gap(text: &str, from: usize, to: usize) -> bool {
    text[from..to]
        .chars()
        .all(|c| is_horiz_ws(c) || is_cmd_punct(c))
}

fn skip_attached(text: &str) -> usize {
    let ws = horiz_ws_len(text);
    let punct = punct_run_len(&text[ws..]);
    if punct == 0 {
        return ws;
    }
    let after = ws + punct;
    after + horiz_ws_len(&text[after..])
}

fn append_copied(out: &mut String, text: &str, capitalize: &mut bool) {
    for c in text.chars() {
        if *capitalize {
            if is_horiz_ws(c) {
                continue;
            }
            if is_line_break(c) {
                out.push(c);
                continue;
            }
            // An opening quote or bracket passes the capital on to the word inside it.
            if matches!(c, '"' | '\'' | '(' | '[' | '“' | '‘') {
                out.push(c);
                continue;
            }
            *capitalize = false;
            if c.is_alphabetic() {
                out.extend(c.to_uppercase());
                continue;
            }
        }
        out.push(c);
    }
}

fn pop_trailing_horiz_ws(out: &mut String) {
    while out.chars().next_back().is_some_and(is_horiz_ws) {
        out.pop();
    }
}

fn horiz_ws_len(text: &str) -> usize {
    text.chars()
        .take_while(|c| is_horiz_ws(*c))
        .map(char::len_utf8)
        .sum()
}

fn punct_run_len(text: &str) -> usize {
    text.chars()
        .take_while(|c| is_cmd_punct(*c))
        .map(char::len_utf8)
        .sum()
}

fn trim_chunk(input: &str) -> String {
    let text = input.trim_matches(is_horiz_ws);
    let Some(break_at) = trailing_break_start(text) else {
        return text.to_string();
    };
    let prefix = text[..break_at].trim_end_matches(is_horiz_ws);
    if prefix.len() == break_at {
        return text.to_string();
    }
    let mut out = String::with_capacity(prefix.len() + text.len() - break_at);
    out.push_str(prefix);
    out.push_str(&text[break_at..]);
    out
}

fn trailing_break_start(text: &str) -> Option<usize> {
    let mut start = None;
    for (idx, c) in text.char_indices().rev() {
        if !is_line_break(c) {
            break;
        }
        start = Some(idx);
    }
    start
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '\'' || c == '\u{2019}'
}

fn is_cmd_punct(c: char) -> bool {
    matches!(c, '.' | ',' | '!' | '?' | ';' | ':')
}

fn is_left_attaching(c: char) -> bool {
    is_cmd_punct(c) || c == ')'
}

fn is_line_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{0085}' | '\u{2028}' | '\u{2029}')
}

fn is_horiz_ws(c: char) -> bool {
    c.is_whitespace() && !is_line_break(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_puts_a_single_space_between_chunks() {
        assert_eq!(join("Hello", "there"), "Hello there");
        assert_eq!(join("  Hello  ", "  there "), "Hello there");
    }

    #[test]
    fn the_capital_after_a_break_skips_an_opening_quote_or_bracket_but_not_a_number() {
        assert_eq!(
            apply_spoken_commands("Done. new line \"hello\""),
            "Done.\n\"Hello\""
        );
        assert_eq!(
            apply_spoken_commands("Done. new line (hello)"),
            "Done.\n(Hello)"
        );
        assert_eq!(
            apply_spoken_commands("Done. new line 4 more"),
            "Done.\n4 more"
        );
    }

    #[test]
    fn join_drops_a_blank_side() {
        assert_eq!(join("Hello", "   "), "Hello");
        assert_eq!(join("   ", "there"), "there");
        assert_eq!(join("  ", "  "), "");
        assert_eq!(join("", ""), "");
        assert_eq!(join("", "there"), "there");
        assert_eq!(join("Hello", ""), "Hello");
    }

    #[test]
    fn join_keeps_a_trailing_break_and_does_not_add_a_space() {
        assert_eq!(join("Hello\n", "there"), "Hello\nthere");
        assert_eq!(join("Hello\n  ", "  there"), "Hello\nthere");
        assert_eq!(join("Hello  \n", "there"), "Hello\nthere");
        assert_eq!(join("Hello\n\n", "there"), "Hello\n\nthere");
        assert_eq!(join("\n", "there"), "\nthere");
    }

    #[test]
    fn join_preserves_unicode_scalars() {
        assert_eq!(join("café", "là"), "café là");
        assert_eq!(join("你好", "世界"), "你好 世界");
        assert_eq!(join("👋", "there"), "👋 there");
    }

    #[test]
    fn spoken_new_line_between_sentences() {
        assert_eq!(
            apply_spoken_commands("Hello there. New line. How are you?"),
            "Hello there.\nHow are you?"
        );
    }

    #[test]
    fn spoken_new_paragraph_between_clauses() {
        assert_eq!(
            apply_spoken_commands("Hi, new paragraph, thanks"),
            "Hi,\n\nThanks"
        );
    }

    #[test]
    fn new_line_inside_a_sentence_stays() {
        let sentence = "We need a new line of products";
        assert_eq!(apply_spoken_commands(sentence), sentence);
        assert_eq!(
            apply_spoken_commands("We need a newline of products"),
            "We need a newline of products"
        );
        assert_eq!(
            apply_spoken_commands("See new line new line soon"),
            "See new line new line soon"
        );
    }

    #[test]
    fn empty_text_stays_empty() {
        assert_eq!(apply_spoken_commands(""), "");
    }

    #[test]
    fn a_command_alone_becomes_a_break() {
        assert_eq!(apply_spoken_commands("new line"), "\n");
        assert_eq!(apply_spoken_commands("new paragraph"), "\n\n");
        assert_eq!(apply_spoken_commands("New line."), "\n");
        assert_eq!(apply_spoken_commands("  new paragraph.  "), "\n\n");
    }

    #[test]
    fn mixed_case_commands() {
        assert_eq!(apply_spoken_commands("NEW LINE."), "\n");
        assert_eq!(apply_spoken_commands("NeW pArAgRaPh"), "\n\n");
        assert_eq!(
            apply_spoken_commands("Hello. nEw LiNe. there"),
            "Hello.\nThere"
        );
    }

    #[test]
    fn repeated_commands_stack() {
        assert_eq!(apply_spoken_commands("new line new line"), "\n\n");
        assert_eq!(
            apply_spoken_commands("new line new line new line"),
            "\n\n\n"
        );
        assert_eq!(apply_spoken_commands("new line new paragraph"), "\n\n\n");
        assert_eq!(apply_spoken_commands("new line. new line."), "\n\n");
        assert_eq!(
            apply_spoken_commands("Hello. new line new line there"),
            "Hello.\n\nThere"
        );
        assert_eq!(
            apply_spoken_commands("See you new line new line"),
            "See you\n\n"
        );
    }

    #[test]
    fn newline_is_a_command_word() {
        assert_eq!(apply_spoken_commands("newline"), "\n");
        assert_eq!(
            apply_spoken_commands("Hello. Newline. There"),
            "Hello.\nThere"
        );
        assert_eq!(apply_spoken_commands("newline newline"), "\n\n");
        assert_eq!(apply_spoken_commands("nonewline"), "nonewline");
        assert_eq!(apply_spoken_commands("newlines"), "newlines");
        assert_eq!(apply_spoken_commands("newlineish"), "newlineish");
    }

    #[test]
    fn a_trailing_command_leaves_the_break() {
        assert_eq!(
            apply_spoken_commands("Hello there. New line"),
            "Hello there.\n"
        );
        assert_eq!(
            apply_spoken_commands("Thanks. new paragraph"),
            "Thanks.\n\n"
        );
        assert_eq!(apply_spoken_commands("Say newline."), "Say\n");
    }

    #[test]
    fn attached_punctuation_is_dropped_and_the_next_word_is_capitalized() {
        assert_eq!(apply_spoken_commands("Wait! New line. ok"), "Wait!\nOk");
        assert_eq!(apply_spoken_commands("Ready: new line; go"), "Ready:\nGo");
        assert_eq!(
            apply_spoken_commands("One? new paragraph! two"),
            "One?\n\nTwo"
        );
        assert_eq!(apply_spoken_commands("new line 2nd"), "\n2nd");
    }

    #[test]
    fn a_break_capitalizes_a_unicode_letter() {
        assert_eq!(apply_spoken_commands("café. new line. là"), "café.\nLà");
        assert_eq!(apply_spoken_commands("👋. new line. there"), "👋.\nThere");
    }

    #[test]
    fn paste_is_unchanged_when_it_does_not_continue() {
        assert_eq!(for_paste("Hello", false), "Hello");
        assert_eq!(for_paste(" Hello", false), " Hello");
        assert_eq!(for_paste("", false), "");
        assert_eq!(for_paste("\nHi", false), "\nHi");
        assert_eq!(for_paste(".end", false), ".end");
    }

    #[test]
    fn continuing_paste_gains_one_leading_space() {
        assert_eq!(for_paste("Hello", true), " Hello");
        assert_eq!(for_paste("there.", true), " there.");
    }

    #[test]
    fn continuing_paste_keeps_empty_breaks_and_left_attaching_punctuation() {
        for text in [
            "", "\n", "\nHi", "\rHi", ".", ",", "!", "?", ";", ":", ")", ".end",
        ] {
            assert_eq!(for_paste(text, true), text, "{text:?}");
        }
    }
}
