//! Caret-aware editing of a plain `String` (char index caret); used by every text field.

pub enum Edit<'a> {
    Insert(&'a str),
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    Up,
    Down,
}

fn byte(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map_or(s.len(), |x| x.0)
}

fn line_start(c: &[char], pos: usize) -> usize {
    c[..pos].iter().rposition(|&x| x == '\n').map_or(0, |i| i + 1)
}

fn line_end(c: &[char], pos: usize) -> usize {
    c[pos..].iter().position(|&x| x == '\n').map_or(c.len(), |i| pos + i)
}

/// Removes the chars `[a, b)` (char indexes, either order); returns the new caret (the start).
pub fn delete_range(buf: &mut String, a: usize, b: usize) -> usize {
    let (from, to) = (a.min(b), a.max(b));
    let (bf, bt) = (byte(buf, from), byte(buf, to));
    buf.replace_range(bf..bt, "");
    from
}

/// The chars `[a, b)` of `text`.
pub fn slice(text: &str, a: usize, b: usize) -> String {
    text.chars().skip(a.min(b)).take(a.max(b) - a.min(b)).collect()
}

/// Char index under a click at (`dx`, `dy`) pixels from the text origin of a monospace field
/// (`char_w` px per char, `line_h` px per line); clamped to the text.
pub fn index_at(text: &str, dx: f32, dy: f32, char_w: f32, line_h: f32) -> usize {
    let lines: Vec<&str> = text.split('\n').collect();
    let li = ((dy / line_h).floor().max(0.0) as usize).min(lines.len() - 1);
    let col = ((dx / char_w) + 0.5).floor().max(0.0) as usize;
    let before: usize = lines[..li].iter().map(|l| l.chars().count() + 1).sum();
    before + col.min(lines[li].chars().count())
}

fn class(c: char) -> u8 {
    if c.is_alphanumeric() || c == '_' { 0 } else if c.is_whitespace() { 1 } else { 2 }
}

/// The word (or run of spaces or symbols) around char index `idx`, as a `[from, to)` range.
pub fn word_at(text: &str, idx: usize) -> (usize, usize) {
    let c: Vec<char> = text.chars().collect();
    if c.is_empty() {
        return (0, 0);
    }
    let i = idx.min(c.len() - 1);
    let k = class(c[i]);
    let (mut a, mut b) = (i, i + 1);
    while a > 0 && class(c[a - 1]) == k {
        a -= 1;
    }
    while b < c.len() && class(c[b]) == k {
        b += 1;
    }
    (a, b)
}

/// Applies `e` at `caret` and returns the new caret (a char index, clamped to the text).
pub fn apply(buf: &mut String, caret: usize, e: Edit) -> usize {
    let c: Vec<char> = buf.chars().collect();
    let len = c.len();
    let pos = caret.min(len);
    match e {
        Edit::Insert(t) => {
            buf.insert_str(byte(buf, pos), t);
            pos + t.chars().count()
        }
        Edit::Backspace if pos > 0 => {
            buf.remove(byte(buf, pos - 1));
            pos - 1
        }
        Edit::Delete if pos < len => {
            buf.remove(byte(buf, pos));
            pos
        }
        Edit::Left => pos.saturating_sub(1),
        Edit::Right => (pos + 1).min(len),
        Edit::Home => line_start(&c, pos),
        Edit::End => line_end(&c, pos),
        Edit::Up => {
            let ls = line_start(&c, pos);
            if ls == 0 {
                return 0;
            }
            let (prev_end, col) = (ls - 1, pos - ls);
            let prev_start = line_start(&c, prev_end);
            prev_start + col.min(prev_end - prev_start)
        }
        Edit::Down => {
            let le = line_end(&c, pos);
            if le == len {
                return len;
            }
            let col = pos - line_start(&c, pos);
            let (ns, ne) = (le + 1, line_end(&c, le + 1));
            ns + col.min(ne - ns)
        }
        _ => pos,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_and_delete_at_the_caret() {
        let mut s = String::from("hello");
        let p = apply(&mut s, 2, Edit::Insert("XY"));
        assert_eq!((s.as_str(), p), ("heXYllo", 4));
        let p = apply(&mut s, p, Edit::Backspace);
        assert_eq!((s.as_str(), p), ("heXllo", 3));
        let p = apply(&mut s, p, Edit::Delete);
        assert_eq!((s.as_str(), p), ("heXlo", 3));
        assert_eq!(apply(&mut s, 0, Edit::Backspace), 0, "nothing before the start");
        assert_eq!(apply(&mut s, 99, Edit::Delete), 5, "caret is clamped to the end, nothing to delete");
    }

    #[test]
    fn arrows_stay_inside_the_text_and_handle_multibyte() {
        let mut s = String::from("é€x");
        assert_eq!(apply(&mut s, 0, Edit::Left), 0);
        assert_eq!(apply(&mut s, 0, Edit::Right), 1);
        assert_eq!(apply(&mut s, 3, Edit::Right), 3);
        let p = apply(&mut s, 1, Edit::Insert("!"));
        assert_eq!((s.as_str(), p), ("é!€x", 2));
        assert_eq!(apply(&mut s, 2, Edit::Backspace), 1);
        assert_eq!(s, "é€x");
    }

    #[test]
    fn clicks_map_to_char_indexes() {
        // 7 px per char, 18 px per line
        assert_eq!(index_at("hello", 0.0, 5.0, 7.0, 18.0), 0);
        assert_eq!(index_at("hello", 10.0, 5.0, 7.0, 18.0), 1, "10 px is closer to the 1st boundary (7) than the 2nd (14)");
        assert_eq!(index_at("hello", 11.0, 5.0, 7.0, 18.0), 2);
        assert_eq!(index_at("hello", 500.0, 5.0, 7.0, 18.0), 5, "past the end");
        assert_eq!(index_at("hello", -20.0, -9.0, 7.0, 18.0), 0, "before the start");
        assert_eq!(index_at("ab\ncdef", 14.0, 20.0, 7.0, 18.0), 5, "second line, column 2");
        assert_eq!(index_at("ab\ncdef", 70.0, 90.0, 7.0, 18.0), 7, "below the last line: its end");
        assert_eq!(index_at("", 30.0, 30.0, 7.0, 18.0), 0);
    }

    #[test]
    fn word_selection() {
        assert_eq!(word_at("redis://host:6379", 2), (0, 5));
        assert_eq!(word_at("redis://host:6379", 5), (5, 8), "the symbols between words");
        assert_eq!(word_at("a  b", 1), (1, 3), "a run of spaces");
        assert_eq!(word_at("abc", 3), (0, 3), "at the end: the last word");
        assert_eq!(word_at("", 0), (0, 0));
    }

    #[test]
    fn delete_range_and_slice() {
        let mut s = String::from("héllo wörld");
        assert_eq!(slice(&s, 1, 4), "éll");
        assert_eq!(slice(&s, 4, 1), "éll", "either order");
        assert_eq!(delete_range(&mut s, 6, 0), 0);
        assert_eq!(s, "wörld");
        assert_eq!(delete_range(&mut s, 1, 1), 1, "an empty range changes nothing");
        assert_eq!(s, "wörld");
        assert_eq!(delete_range(&mut s, 3, 99), 3, "clamped to the text");
        assert_eq!(s, "wör");
    }

    #[test]
    fn home_end_up_down_on_several_lines() {
        let mut s = String::from("abc\nde\nfghij");
        assert_eq!(apply(&mut s, 5, Edit::Home), 4);
        assert_eq!(apply(&mut s, 5, Edit::End), 6);
        assert_eq!(apply(&mut s, 2, Edit::Down), 6, "column 2 clamps to the short line end");
        assert_eq!(apply(&mut s, 6, Edit::Down), 9, "next line, column 2");
        assert_eq!(apply(&mut s, 9, Edit::Up), 6);
        assert_eq!(apply(&mut s, 2, Edit::Up), 0, "first line: go to the start");
        assert_eq!(apply(&mut s, 9, Edit::Down), 12, "last line: go to the end");
    }
}
