//! Файлы Steam KeyValues (.vdf, .acf, .vcfg, cs2_video.txt).
//!
//! Правка точечная: меняется только нужный фрагмент текста, остальное остаётся байт в байт —
//! вместе с комментариями, порядком ключей и отступами.

use std::ops::Range;

#[derive(Debug)]
struct Node {
    /// Весь узел: от кавычки ключа до конца значения или закрывающей скобки.
    span: Range<usize>,
    key: String,
    value: Content,
}

#[derive(Debug)]
enum Content {
    /// Содержимое без кавычек, как записано в файле.
    Text(Range<usize>),
    Section(Section),
}

#[derive(Debug)]
struct Section {
    nodes: Vec<Node>,
    /// Где вставлять новые узлы: закрывающая скобка или конец файла.
    end: usize,
}

enum Token {
    Open,
    Close,
    Text { span: Range<usize>, inner: Range<usize> },
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
}

impl Parser<'_> {
    fn next(&mut self) -> Option<Token> {
        let b = self.text.as_bytes();
        loop {
            match b.get(self.pos)? {
                c if c.is_ascii_whitespace() => self.pos += 1,
                b'/' if b.get(self.pos + 1) == Some(&b'/') => {
                    self.pos += self.text[self.pos..].find('\n').unwrap_or(b.len() - self.pos);
                }
                _ => break,
            }
        }
        let start = self.pos;
        self.pos += 1;
        match b[start] {
            b'{' => Some(Token::Open),
            b'}' => Some(Token::Close),
            b'"' => {
                while self.pos < b.len() && b[self.pos] != b'"' {
                    self.pos += if b[self.pos] == b'\\' { 2 } else { 1 };
                }
                let inner = start + 1..self.pos.min(b.len());
                self.pos = (self.pos + 1).min(b.len());
                Some(Token::Text { span: start..self.pos, inner })
            }
            _ => {
                while self.pos < b.len() && !b[self.pos].is_ascii_whitespace() && !matches!(b[self.pos], b'{' | b'}' | b'"') {
                    self.pos += 1;
                }
                Some(Token::Text { span: start..self.pos, inner: start..self.pos })
            }
        }
    }

    fn section(&mut self) -> Section {
        let mut nodes = vec![];
        loop {
            let before = self.pos;
            let (span, key) = match self.next() {
                None => return Section { nodes, end: self.text.len() },
                Some(Token::Close) => return Section { nodes, end: self.pos - 1 },
                Some(Token::Open) => continue,
                Some(Token::Text { span, inner }) => (span, inner),
            };
            let key = unescape(&self.text[key]);
            match self.next() {
                Some(Token::Open) => {
                    let value = Content::Section(self.section());
                    nodes.push(Node { span: span.start..self.pos, key, value });
                }
                Some(Token::Text { span: v, inner }) => {
                    let mut end = v.end;
                    // Условие вида [$WIN32] относится к этому же узлу
                    let save = self.pos;
                    match self.next() {
                        Some(Token::Text { span: c, .. }) if self.text[c.clone()].starts_with('[') => end = c.end,
                        _ => self.pos = save,
                    }
                    nodes.push(Node { span: span.start..end, key, value: Content::Text(inner) });
                }
                // Ключ без значения: файл повреждён, дальше не разбираем
                _ => {
                    self.pos = before;
                    return Section { nodes, end: before };
                }
            }
        }
    }
}

fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut it = raw.chars();
    while let Some(c) = it.next() {
        match (c, if c == '\\' { it.next() } else { None }) {
            ('\\', Some('n')) => out.push('\n'),
            ('\\', Some('t')) => out.push('\t'),
            ('\\', Some(x)) => out.push(x),
            _ => out.push(c),
        }
    }
    out
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\t', "\\t")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vdf {
    text: String,
}

impl Vdf {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }

    pub fn read(path: &std::path::Path) -> Option<Self> {
        std::fs::read_to_string(path).ok().map(Self::new)
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn parse(&self) -> Section {
        let bom = if self.text.starts_with('\u{feff}') { 3 } else { 0 };
        Parser { text: &self.text, pos: bom }.section()
    }

    /// Имена узлов раздела. Пустой путь — корень. `None` — такого раздела нет.
    pub fn keys(&self, path: &[&str]) -> Option<Vec<String>> {
        let root = self.parse();
        find_section(&root, path).map(|s| s.nodes.iter().map(|n| n.key.clone()).collect())
    }

    pub fn get(&self, path: &[&str]) -> Option<String> {
        let root = self.parse();
        let (leaf, parents) = path.split_last()?;
        find_section(&root, parents)?.nodes.iter().find_map(|n| match &n.value {
            Content::Text(r) if n.key.eq_ignore_ascii_case(leaf) => Some(unescape(&self.text[r.clone()])),
            _ => None,
        })
    }

    /// Ставит значение, создавая недостающие разделы. `true` — текст изменился.
    pub fn set(&mut self, path: &[&str], value: &str) -> bool {
        let Some((leaf, parents)) = path.split_last() else { return false };
        let root = self.parse();
        let mut section = &root;
        let mut depth = 0;
        for p in parents {
            match child(section, p) {
                Some(s) => section = s,
                None => break,
            }
            depth += 1;
        }
        if depth == parents.len() {
            let old = section.nodes.iter().find_map(|n| match &n.value {
                Content::Text(r) if n.key.eq_ignore_ascii_case(leaf) => Some(r.clone()),
                _ => None,
            });
            if let Some(r) = old {
                if unescape(&self.text[r.clone()]) == value {
                    return false;
                }
                self.text.replace_range(r, &escape(value));
                return true;
            }
        }
        let at = section.end;
        self.insert(at, depth, &parents[depth..], leaf, value);
        true
    }

    fn insert(&mut self, at: usize, depth: usize, sections: &[&str], leaf: &str, value: &str) {
        let nl = if self.text.contains("\r\n") { "\r\n" } else { "\n" };
        let tab = |n: usize| "\t".repeat(n);
        let mut new = String::new();
        for (i, s) in sections.iter().enumerate() {
            let t = tab(depth + i);
            new += &format!("{t}\"{}\"{nl}{t}{{{nl}", escape(s));
        }
        new += &format!("{}\"{}\"\t\t\"{}\"{nl}", tab(depth + sections.len()), escape(leaf), escape(value));
        for i in (0..sections.len()).rev() {
            new += &format!("{}}}{nl}", tab(depth + i));
        }
        // Обычно скобка стоит на своей строке — новая строка встаёт перед ней
        let line = self.text[..at].rfind('\n').map_or(0, |i| i + 1);
        if self.text[line..at].trim().is_empty() {
            self.text.insert_str(line, &new);
        } else {
            self.text.insert_str(at, &format!("{nl}{new}"));
        }
    }

    /// Удаляет значение (разделы не трогает). `true` — значение было.
    pub fn remove(&mut self, path: &[&str]) -> bool {
        let Some((leaf, parents)) = path.split_last() else { return false };
        let root = self.parse();
        let Some(section) = find_section(&root, parents) else { return false };
        let node = section.nodes.iter().find(|n| matches!(n.value, Content::Text(_)) && n.key.eq_ignore_ascii_case(leaf));
        let Some(mut r) = node.map(|n| n.span.clone()) else { return false };
        // Если на строке больше ничего нет, удаляется вся строка
        let start = self.text[..r.start].rfind('\n').map_or(0, |i| i + 1);
        let end = self.text[r.end..].find('\n').map_or(self.text.len(), |i| r.end + i + 1);
        if self.text[start..r.start].trim().is_empty() && self.text[r.end..end].trim().is_empty() {
            r = start..end;
        }
        self.text.replace_range(r, "");
        true
    }
}

fn child<'a>(s: &'a Section, key: &str) -> Option<&'a Section> {
    s.nodes.iter().find_map(|n| match &n.value {
        Content::Section(c) if n.key.eq_ignore_ascii_case(key) => Some(c),
        _ => None,
    })
}

fn find_section<'a>(root: &'a Section, path: &[&str]) -> Option<&'a Section> {
    path.iter().try_fold(root, |s, p| child(s, p))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "// комментарий\r\n\"libraryfolders\"\r\n{\r\n\t\"0\"\r\n\t{\r\n\t\t\"path\"\t\t\"C:\\\\Steam \\\"x\\\"\"\r\n\t\t\"apps\"\r\n\t\t{\r\n\t\t\t\"730\"\t\t\"1\"\r\n\t\t}\r\n\t}\r\n}\r\n";

    #[test]
    fn reads_values() {
        let v = Vdf::new(SAMPLE);
        assert_eq!(v.get(&["LibraryFolders", "0", "Path"]).as_deref(), Some("C:\\Steam \"x\""));
        assert_eq!(v.keys(&["libraryfolders", "0", "apps"]), Some(vec!["730".into()]));
        assert_eq!(v.get(&["libraryfolders", "0", "apps"]), None);
        assert_eq!(v.keys(&["нет"]), None);
    }

    #[test]
    fn edits_touch_only_the_value() {
        let mut v = Vdf::new(SAMPLE);
        assert!(!v.set(&["libraryfolders", "0", "apps", "730"], "1"));
        assert_eq!(v.text(), SAMPLE);
        assert!(v.set(&["libraryfolders", "0", "apps", "730"], "2"));
        assert_eq!(v.text(), SAMPLE.replace("\"1\"", "\"2\""));
    }

    #[test]
    fn added_value_can_be_removed_without_a_trace() {
        let mut v = Vdf::new(SAMPLE);
        let path = ["libraryfolders", "0", "new \"key\""];
        assert!(v.set(&path, "a\\b"));
        assert_eq!(v.get(&path).as_deref(), Some("a\\b"));
        assert!(v.text().contains("\r\n\t\t\"new \\\"key\\\"\"\t\t\"a\\\\b\"\r\n\t}"));
        assert!(v.remove(&path) && !v.remove(&path));
        assert_eq!(v.text(), SAMPLE);
    }

    #[test]
    fn creates_missing_sections() {
        let mut v = Vdf::new("\"A\"\n{\n}\n");
        assert!(v.set(&["A", "B", "C"], "1"));
        assert_eq!(v.text(), "\"A\"\n{\n\t\"B\"\n\t{\n\t\t\"C\"\t\t\"1\"\n\t}\n}\n");
        let mut empty = Vdf::new("");
        assert!(empty.set(&["A", "C"], "1"));
        assert_eq!(empty.get(&["a", "c"]).as_deref(), Some("1"));
    }

    #[test]
    fn survives_one_line_conditions_and_damage() {
        let mut v = Vdf::new("A { x 1 [$WIN32] y 2 }");
        assert_eq!(v.get(&["A", "y"]).as_deref(), Some("2"));
        assert!(v.set(&["A", "z"], "3") && v.remove(&["A", "x"]));
        assert_eq!((v.get(&["A", "x"]), v.get(&["A", "z"]).as_deref()), (None, Some("3")));
        for bad in ["\"a\" {", "\"a", "}", "\"a\" }", "\"a\\", "{{{", "\"a\" \"b"] {
            let mut v = Vdf::new(bad);
            v.keys(&[]);
            v.set(&["a", "q"], "1");
            v.remove(&["a", "q"]);
        }
    }
}
