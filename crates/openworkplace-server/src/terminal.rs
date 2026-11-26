//! Making text from a message (or from DNS) safe to print: nothing in it may move the
//! cursor, recolour, rewrite earlier lines, set the window title or reorder what the
//! reader sees.

/// Characters that act on a terminal or on how the line reads: C0, DEL and C1 controls,
/// line and paragraph separators, bidirectional controls and invisible format marks.
fn hostile(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{61c}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}'
        )
}

fn escape(text: &str, keep: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if hostile(c) && !keep(c) {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

/// A value shown on one line.
pub fn line(text: &str) -> String {
    escape(text, |_| false)
}

/// A body: its line ends and tabs stay, and every line starts with `| ` so that it
/// cannot pose as this program's own output.
pub fn block(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let mut out = String::with_capacity(text.len());
    for l in text.strip_suffix('\n').unwrap_or(&text).split('\n') {
        out.push_str("| ");
        out.push_str(&escape(l, |c| c == '\t'));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_that_drives_a_terminal_survives() {
        let evil = "a\x1b]0;t\x07\x1b[2J\r\n\tb\u{9b}1m\u{7f}\u{202e}c\u{2028}\0é";
        let one = line(evil);
        assert!(!one.chars().any(hostile), "{one:?}");
        assert!(one.contains("\\u{1b}") && one.contains("\\u{202e}") && one.ends_with('é'));
        let many = block(evil);
        assert!(
            many.chars().all(|c| !hostile(c) || c == '\n' || c == '\t'),
            "{many:?}"
        );
        // A lone carriage return would overwrite the line.
        assert!(block("real\rfake").contains("real\\u{d}fake"));
    }

    #[test]
    fn every_body_line_is_marked() {
        assert_eq!(block("one\r\nBlocked: 0\n\n"), "| one\n| Blocked: 0\n| \n");
    }
}
