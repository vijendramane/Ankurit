//! JavaScript-style regular expressions, so patterns copied from the old server (and lib/agri-data.json) behave the same:
//! \d \w \b are ASCII-only as in JavaScript; look-ahead / look-behind work (fancy-regex is used only for those patterns).

use std::borrow::Cow;

/// One capture group of a match: (start, end, text), or None when the group did not take part.
pub type Group<'t> = Option<(usize, usize, &'t str)>;

pub enum JsRe {
    Plain(regex::Regex),
    Fancy(fancy_regex::Regex),
}

const W: &str = "0-9A-Za-z_";

fn translate(src: &str, fancy: bool) -> String {
    let mut out = String::with_capacity(src.len() + 16);
    let mut in_class = false;
    let mut it = src.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' {
            let Some(n) = it.next() else {
                out.push_str("\\\\");
                break;
            };
            match n {
                'd' => out.push_str(if in_class { "0-9" } else { "[0-9]" }),
                'D' => out.push_str(if in_class { "\\D" } else { "[^0-9]" }),
                'w' => {
                    if in_class {
                        out.push_str(W);
                    } else {
                        out.push('[');
                        out.push_str(W);
                        out.push(']');
                    }
                }
                'W' => {
                    if in_class {
                        out.push_str("\\W");
                    } else {
                        out.push_str("[^");
                        out.push_str(W);
                        out.push(']');
                    }
                }
                'b' if in_class => out.push_str("\\x08"),
                'b' => out.push_str(if fancy { "(?:(?<=[0-9A-Za-z_])(?![0-9A-Za-z_])|(?<![0-9A-Za-z_])(?=[0-9A-Za-z_]))" } else { "(?-u:\\b)" }),
                'B' => out.push_str(if fancy { "(?:(?<=[0-9A-Za-z_])(?=[0-9A-Za-z_])|(?<![0-9A-Za-z_])(?![0-9A-Za-z_]))" } else { "(?-u:\\B)" }),
                'u' => {
                    let hex: String = (0..4).filter_map(|_| it.next()).collect();
                    out.push_str(&format!("\\x{{{}}}", hex));
                }
                '/' => out.push('/'),
                '-' if in_class => out.push_str("\\-"),
                _ => {
                    out.push('\\');
                    out.push(n);
                }
            }
            continue;
        }
        if in_class {
            match c {
                ']' => {
                    in_class = false;
                    out.push(']');
                }
                '[' => out.push_str("\\["),
                '&' => out.push_str("\\x26"),
                '~' => out.push_str("\\x7E"),
                _ => out.push(c),
            }
        } else {
            if c == '[' {
                in_class = true;
                out.push('[');
                if it.peek() == Some(&'^') {
                    out.push('^');
                    it.next();
                }
                if it.peek() == Some(&']') {
                    out.push_str("\\]");
                    it.next();
                }
                continue;
            }
            out.push(c);
        }
    }
    out
}

impl JsRe {
    /// `flags`: "i" for case-insensitive (other JavaScript flags such as "g" do not change a single match).
    pub fn new(src: &str, flags: &str) -> JsRe {
        let fancy = src.contains("(?=") || src.contains("(?!") || src.contains("(?<=") || src.contains("(?<!");
        let mut p = translate(src, fancy);
        if flags.contains('i') {
            p = format!("(?i){}", p);
        }
        if fancy {
            JsRe::Fancy(fancy_regex::Regex::new(&p).unwrap_or_else(|e| panic!("bad pattern {:?}: {}", src, e)))
        } else {
            JsRe::Plain(regex::Regex::new(&p).unwrap_or_else(|e| panic!("bad pattern {:?}: {}", src, e)))
        }
    }
    pub fn i(src: &str) -> JsRe {
        JsRe::new(src, "i")
    }
    pub fn cs(src: &str) -> JsRe {
        JsRe::new(src, "")
    }
    pub fn is_match(&self, s: &str) -> bool {
        match self {
            JsRe::Plain(r) => r.is_match(s),
            JsRe::Fancy(r) => r.is_match(s).unwrap_or(false),
        }
    }
    /// First match: (start, end) byte offsets.
    pub fn find(&self, s: &str) -> Option<(usize, usize)> {
        match self {
            JsRe::Plain(r) => r.find(s).map(|m| (m.start(), m.end())),
            JsRe::Fancy(r) => r.find(s).ok().flatten().map(|m| (m.start(), m.end())),
        }
    }
    /// Groups of the first match (index 0 = whole match); None for a group that did not take part.
    pub fn captures<'t>(&self, s: &'t str) -> Option<Vec<Group<'t>>> {
        match self {
            JsRe::Plain(r) => r.captures(s).map(|c| (0..c.len()).map(|i| c.get(i).map(|m| (m.start(), m.end(), m.as_str()))).collect()),
            JsRe::Fancy(r) => {
                r.captures(s).ok().flatten().map(|c| (0..c.len()).map(|i| c.get(i).map(|m| (m.start(), m.end(), m.as_str()))).collect())
            }
        }
    }
    /// Text of group `g` of the first match.
    pub fn group<'t>(&self, s: &'t str, g: usize) -> Option<&'t str> {
        self.captures(s).and_then(|c| c.get(g).copied().flatten().map(|x| x.2))
    }
    /// Every match (non-overlapping, left to right), with its groups.
    pub fn captures_all<'t>(&self, s: &'t str) -> Vec<Vec<Group<'t>>> {
        match self {
            JsRe::Plain(r) => {
                r.captures_iter(s).map(|c| (0..c.len()).map(|i| c.get(i).map(|m| (m.start(), m.end(), m.as_str()))).collect()).collect()
            }
            JsRe::Fancy(r) => r
                .captures_iter(s)
                .filter_map(|c| c.ok())
                .map(|c| (0..c.len()).map(|i| c.get(i).map(|m| (m.start(), m.end(), m.as_str()))).collect())
                .collect(),
        }
    }
    /// replace(/…/g, rep) with $1-style references.
    pub fn replace_all<'t>(&self, s: &'t str, rep: &str) -> Cow<'t, str> {
        match self {
            JsRe::Plain(r) => r.replace_all(s, rep),
            JsRe::Fancy(r) => r.replace_all(s, rep),
        }
    }
    /// replace(/…/, rep) — first match only.
    pub fn replace<'t>(&self, s: &'t str, rep: &str) -> Cow<'t, str> {
        match self {
            JsRe::Plain(r) => r.replace(s, rep),
            JsRe::Fancy(r) => r.replace(s, rep),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ascii_word_rules() {
        assert!(JsRe::i(r"\burea\b").is_match("Urea 46%"));
        assert!(JsRe::i(r"\burea\b").is_match("युरियाurea")); // Devanagari is not a word character in JavaScript
        assert!(!JsRe::i(r"\d").is_match("४"));
        assert!(JsRe::i(r"(?<!cy)permethrin").is_match("permethrin 25 ec"));
        assert!(!JsRe::i(r"(?<!cy)permethrin").is_match("cypermethrin"));
        assert!(JsRe::i(r"(?<!\w)ab\b(?![\s-]*x)").is_match("ab c"));
        assert_eq!(JsRe::i(r"[^a-z0-9\u0900-\u097f ]+").replace_all("ab-युरिया!", " "), "ab युरिया ");
        assert!(JsRe::i(r"w\/w").is_match("5% w/w"));
    }
}
