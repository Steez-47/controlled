//! Minimal, formatting-preserving editor for Steam's text KeyValues files
//! (`localconfig.vdf`). Only the edited value token (or an inserted block)
//! changes; every other byte of the file is kept as-is.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VdfError(pub String);

impl fmt::Display for VdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for VdfError {}

#[derive(Debug, Clone)]
enum Tok {
    /// A string token; `start..end` spans the token including its quotes.
    Str { value: String, start: usize, end: usize },
    Open,
    Close(usize),
}

fn tokenize(src: &str) -> Result<Vec<Tok>, VdfError> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        match b[i] {
            c if c.is_ascii_whitespace() => i += 1,
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'{' => {
                out.push(Tok::Open);
                i += 1;
            }
            b'}' => {
                out.push(Tok::Close(i));
                i += 1;
            }
            b'"' => {
                let start = i;
                i += 1;
                let mut value = Vec::new();
                loop {
                    match b.get(i) {
                        None => return Err(VdfError("unterminated string".into())),
                        Some(b'\\') if i + 1 < b.len() => {
                            match b[i + 1] {
                                b'n' => value.push(b'\n'),
                                b't' => value.push(b'\t'),
                                c => value.push(c),
                            }
                            i += 2;
                        }
                        Some(b'"') => {
                            i += 1;
                            break;
                        }
                        Some(&c) => {
                            value.push(c);
                            i += 1;
                        }
                    }
                }
                out.push(Tok::Str { value: String::from_utf8_lossy(&value).into_owned(), start, end: i });
            }
            _ => {
                // Unquoted token (rare in Steam files): read to whitespace / brace.
                let start = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'{' && b[i] != b'}' && b[i] != b'"' {
                    i += 1;
                }
                out.push(Tok::Str { value: src[start..i].to_string(), start, end: i });
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone)]
enum Node {
    Value { value: String, start: usize, end: usize },
    Block { close: usize, children: Vec<(String, Node)> },
}

fn parse_block(toks: &[Tok], pos: &mut usize, close_at_eof: bool) -> Result<(Vec<(String, Node)>, usize), VdfError> {
    let mut children = Vec::new();
    loop {
        match toks.get(*pos) {
            None if close_at_eof => return Ok((children, usize::MAX)),
            None => return Err(VdfError("unexpected end of file (missing '}')".into())),
            Some(Tok::Close(p)) => {
                *pos += 1;
                if close_at_eof {
                    return Err(VdfError("unbalanced '}'".into()));
                }
                return Ok((children, *p));
            }
            Some(Tok::Open) => return Err(VdfError("'{' without a key".into())),
            Some(Tok::Str { value: key, .. }) => {
                let key = key.clone();
                *pos += 1;
                match toks.get(*pos) {
                    Some(Tok::Str { value, start, end }) => {
                        children.push((key, Node::Value { value: value.clone(), start: *start, end: *end }));
                        *pos += 1;
                    }
                    Some(Tok::Open) => {
                        *pos += 1;
                        let (kids, close) = parse_block(toks, pos, false)?;
                        children.push((key, Node::Block { close, children: kids }));
                    }
                    _ => return Err(VdfError(format!("key '{key}' has no value"))),
                }
            }
        }
    }
}

/// A parsed KeyValues document that remembers byte spans for in-place edits.
#[derive(Debug, Clone)]
pub struct VdfDoc {
    src: String,
    root: Vec<(String, Node)>,
}

fn find<'a>(children: &'a [(String, Node)], key: &str) -> Option<&'a Node> {
    // Steam keys are case-insensitive; the last duplicate wins like Steam's parser.
    children.iter().rev().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, n)| n)
}

/// Escape a value for a quoted VDF string.
pub fn escape(v: &str) -> String {
    v.replace('\\', "\\\\").replace('"', "\\\"")
}

impl VdfDoc {
    pub fn parse(src: impl Into<String>) -> Result<Self, VdfError> {
        let src = src.into();
        let toks = tokenize(&src)?;
        let mut pos = 0;
        let (root, _) = parse_block(&toks, &mut pos, true)?;
        Ok(Self { src, root })
    }

    pub fn text(&self) -> &str {
        &self.src
    }

    fn node(&self, path: &[&str]) -> Option<&Node> {
        let (first, rest) = path.split_first()?;
        let mut node = find(&self.root, first)?;
        for key in rest {
            match node {
                Node::Block { children, .. } => node = find(children, key)?,
                Node::Value { .. } => return None,
            }
        }
        Some(node)
    }

    /// The string value at `path`, if present.
    pub fn get(&self, path: &[&str]) -> Option<&str> {
        match self.node(path)? {
            Node::Value { value, .. } => Some(value),
            Node::Block { .. } => None,
        }
    }

    /// Whether a block exists at `path`.
    pub fn has_block(&self, path: &[&str]) -> bool {
        matches!(self.node(path), Some(Node::Block { .. }))
    }

    /// Child keys of the block at `path`.
    pub fn keys(&self, path: &[&str]) -> Vec<String> {
        match self.node(path) {
            Some(Node::Block { children, .. }) => children.iter().map(|(k, _)| k.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// Set the string at `path`, creating missing blocks. The first path
    /// element (the document root block) must already exist.
    pub fn set(&mut self, path: &[&str], value: &str) -> Result<(), VdfError> {
        if path.len() < 2 {
            return Err(VdfError("path must name a key inside the root block".into()));
        }
        if let Some(Node::Value { start, end, .. }) = self.node(path) {
            let (start, end) = (*start, *end);
            self.src.replace_range(start..end, &format!("\"{}\"", escape(value)));
            return self.reparse();
        }
        // Deepest existing block along the path.
        let mut depth = 0;
        let mut close = None;
        for d in 1..path.len() {
            match self.node(&path[..d]) {
                Some(Node::Block { close: c, .. }) => {
                    depth = d;
                    close = Some(*c);
                }
                Some(Node::Value { .. }) => {
                    return Err(VdfError(format!("'{}' is a value, not a block", path[..d].join("/"))))
                }
                None => break,
            }
        }
        let Some(close) = close.filter(|c| *c != usize::MAX) else {
            return Err(VdfError(format!("block '{}' not found", path[0])));
        };
        // Build the missing tail, indented like Steam (one tab per level).
        let mut text = String::new();
        let missing = &path[depth..];
        for (i, key) in missing.iter().enumerate() {
            let indent = "\t".repeat(depth + i);
            if i + 1 == missing.len() {
                text.push_str(&format!("{indent}\"{}\"\t\t\"{}\"\n", escape(key), escape(value)));
            } else {
                text.push_str(&format!("{indent}\"{}\"\n{indent}{{\n", escape(key)));
            }
        }
        for i in (0..missing.len().saturating_sub(1)).rev() {
            text.push_str(&format!("{}}}\n", "\t".repeat(depth + i)));
        }
        // Insert at the start of the line holding the parent's closing brace.
        let line_start = self.src[..close].rfind('\n').map(|p| p + 1).unwrap_or(close);
        let at = if self.src[line_start..close].trim().is_empty() { line_start } else { close };
        if at == close {
            text.insert(0, '\n');
        }
        self.src.insert_str(at, &text);
        self.reparse()
    }

    fn reparse(&mut self) -> Result<(), VdfError> {
        *self = Self::parse(std::mem::take(&mut self.src))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\t\t\t\t\t\"252950\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"1795485037\"\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n\t\"WebStorage\"\n\t{\n\t\t\"x\"\t\t\"{\\\"a\\\":1}\"\n\t}\n\t\"apps\"\n\t{\n\t\t\"252950\"\n\t\t{\n\t\t\t\"UseSteamControllerConfig\"\t\t\"1\"\n\t\t}\n\t}\n}\n";

    const LAUNCH: [&str; 7] = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps", "252950", "LaunchOptions"];

    #[test]
    fn reads_values_and_escapes() {
        let d = VdfDoc::parse(SAMPLE).unwrap();
        assert_eq!(d.get(&LAUNCH), Some(""));
        assert_eq!(d.get(&["UserLocalConfigStore", "apps", "252950", "UseSteamControllerConfig"]), Some("1"));
        assert_eq!(d.get(&["UserLocalConfigStore", "WebStorage", "x"]), Some("{\"a\":1}"));
        assert_eq!(d.get(&["userlocalconfigstore", "APPS", "252950", "usesteamcontrollerconfig"]), Some("1"));
        assert!(d.has_block(&["UserLocalConfigStore", "apps", "252950"]));
    }

    #[test]
    fn replaces_only_the_value_token() {
        let mut d = VdfDoc::parse(SAMPLE).unwrap();
        d.set(&LAUNCH, "A=\"b c\" %command%").unwrap();
        assert_eq!(d.get(&LAUNCH), Some("A=\"b c\" %command%"));
        let expected = SAMPLE.replace(
            "\"LaunchOptions\"\t\t\"\"",
            "\"LaunchOptions\"\t\t\"A=\\\"b c\\\" %command%\"",
        );
        assert_eq!(d.text(), expected);
        d.set(&["UserLocalConfigStore", "apps", "252950", "UseSteamControllerConfig"], "0").unwrap();
        assert!(d.text().contains("\"UseSteamControllerConfig\"\t\t\"0\""));
    }

    #[test]
    fn inserts_missing_keys_and_blocks() {
        let mut d = VdfDoc::parse(SAMPLE).unwrap();
        d.set(&["UserLocalConfigStore", "apps", "252950", "SteamControllerRumble"], "-1").unwrap();
        d.set(&["UserLocalConfigStore", "apps", "999", "UseSteamControllerConfig"], "0").unwrap();
        d.set(&["UserLocalConfigStore", "Software", "Valve", "Steam", "apps", "7", "LaunchOptions"], "x").unwrap();
        assert_eq!(d.get(&["UserLocalConfigStore", "apps", "252950", "SteamControllerRumble"]), Some("-1"));
        assert_eq!(d.get(&["UserLocalConfigStore", "apps", "999", "UseSteamControllerConfig"]), Some("0"));
        assert_eq!(d.get(&["UserLocalConfigStore", "Software", "Valve", "Steam", "apps", "7", "LaunchOptions"]), Some("x"));
        // Existing data untouched.
        assert_eq!(d.get(&LAUNCH), Some(""));
        assert!(d.text().contains("\t\t\"999\"\n\t\t{\n\t\t\t\"UseSteamControllerConfig\"\t\t\"0\"\n\t\t}\n"));
        VdfDoc::parse(d.text().to_string()).unwrap();
    }

    #[test]
    fn rejects_bad_paths_and_input() {
        let mut d = VdfDoc::parse(SAMPLE).unwrap();
        assert!(d.set(&["Nope", "a"], "1").is_err());
        assert!(d.set(&["UserLocalConfigStore", "apps", "252950", "UseSteamControllerConfig", "x"], "1").is_err());
        assert!(VdfDoc::parse("\"a\" { \"b\" \"c\"").is_err());
        assert!(VdfDoc::parse("\"a\" \"unterminated").is_err());
    }
}
