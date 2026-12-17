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
