//! A small syntax highlighter for the file viewer: keywords, strings,
//! comments and numbers of common languages, one line at a time, carrying
//! only whether a block comment or a multi-line string is open into the
//! next line. No grammar and no dependency: the viewer tokenizes just the
//! lines on screen (cached per line), so a 4 MiB file opens at once.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Keyword,
    String,
    Comment,
    Number,
}

/// What is still open at a line's end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Normal,
    /// Inside the language's block comment.
    Block,
    /// Inside a string that spans lines, closed by this delimiter.
    Str(&'static str),
}

pub struct Lang {
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    /// Quotes of one-line strings (a backslash escapes).
    quotes: &'static [char],
    /// Delimiters of strings that may span lines (no escapes inside).
    multi: &'static [&'static str],
    keywords: &'static [&'static str],
}

const C_LIKE_BLOCK: Option<(&str, &str)> = Some(("/*", "*/"));

static RUST: Lang = Lang {
    line: &["//"],
    block: C_LIKE_BLOCK,
    quotes: &['"'],
    multi: &[],
    keywords: &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in",
        "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
        "unsafe", "use", "where", "while",
    ],
};
static GO: Lang = Lang {
    line: &["//"],
    block: C_LIKE_BLOCK,
    quotes: &['"', '\''],
    multi: &["`"],
    keywords: &[
        "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "false", "for", "func", "go", "goto", "if",
        "import", "interface", "map", "nil", "package", "range", "return", "select", "struct", "switch", "true", "type", "var",
    ],
};
static JS: Lang = Lang {
    line: &["//"],
    block: C_LIKE_BLOCK,
    quotes: &['"', '\''],
    multi: &["`"],
    keywords: &[
        "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "default", "delete", "do", "else", "enum", "export",
        "extends", "false", "finally", "for", "from", "function", "if", "implements", "import", "in", "instanceof", "interface", "let", "new",
        "null", "of", "private", "protected", "public", "readonly", "return", "static", "super", "switch", "this", "throw", "true", "try", "type",
        "typeof", "undefined", "var", "void", "while", "yield",
    ],
};
static PYTHON: Lang = Lang {
    line: &["#"],
    block: None,
    quotes: &['"', '\''],
    multi: &["\"\"\"", "'''"],
    keywords: &[
        "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "False", "finally", "for",
        "from", "global", "if", "import", "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return", "self", "True", "try",
        "while", "with", "yield",
    ],
};
static SHELL: Lang = Lang {
    line: &["#"],
    block: None,
    quotes: &['"', '\''],
    multi: &[],
    keywords: &[
        "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function", "if", "in", "local", "readonly", "return", "set", "then",
        "until", "while",
    ],
};
static C: Lang = Lang {
    line: &["//"],
    block: C_LIKE_BLOCK,
    quotes: &['"', '\''],
    multi: &[],
    keywords: &[
        "abstract", "auto", "bool", "break", "case", "catch", "char", "class", "const", "continue", "default", "delete", "do", "double", "else",
        "enum", "extends", "extern", "false", "final", "float", "for", "fun", "if", "import", "int", "interface", "let", "long", "namespace",
        "new", "null", "nullptr", "override", "package", "private", "protected", "public", "return", "short", "signed", "sizeof", "static",
        "struct", "switch", "template", "this", "throw", "true", "try", "typedef", "union", "unsigned", "using", "val", "var", "virtual", "void",
        "volatile", "when", "while",
    ],
};
static DATA: Lang = Lang { line: &["#"], block: None, quotes: &['"', '\''], multi: &[], keywords: &["true", "false", "null", "yes", "no"] };
static JSON: Lang = Lang { line: &[], block: None, quotes: &['"'], multi: &[], keywords: &["true", "false", "null"] };
static CSS: Lang = Lang { line: &[], block: C_LIKE_BLOCK, quotes: &['"', '\''], multi: &[], keywords: &["important"] };
static MARKUP: Lang = Lang { line: &[], block: Some(("<!--", "-->")), quotes: &['"'], multi: &[], keywords: &[] };
static SQL: Lang = Lang {
    line: &["--"],
    block: C_LIKE_BLOCK,
    quotes: &['\''],
    multi: &[],
    keywords: &[
        "and", "as", "by", "create", "delete", "from", "group", "insert", "into", "join", "left", "limit", "not", "null", "on", "or", "order",
        "select", "set", "table", "update", "values", "where", "AND", "AS", "BY", "CREATE", "DELETE", "FROM", "GROUP", "INSERT", "INTO", "JOIN",
        "LEFT", "LIMIT", "NOT", "NULL", "ON", "OR", "ORDER", "SELECT", "SET", "TABLE", "UPDATE", "VALUES", "WHERE",
    ],
};
static RUBY: Lang = Lang {
    line: &["#"],
    block: None,
    quotes: &['"', '\''],
    multi: &[],
    keywords: &[
        "begin", "class", "def", "do", "else", "elsif", "end", "ensure", "false", "if", "module", "nil", "require", "rescue", "return", "self",
        "true", "unless", "until", "while", "yield",
    ],
};
static LUA: Lang = Lang {
    line: &["--"],
    block: None,
    quotes: &['"', '\''],
    multi: &[],
    keywords: &["and", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local", "nil", "not", "or", "return", "then", "true", "while"],
};

/// The language of a file by its name, if the viewer colours it.
pub fn lang_for(path: &str) -> Option<&'static Lang> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if matches!(name, "Dockerfile" | "Makefile" | ".bashrc" | ".zshrc" | ".profile" | ".gitignore" | ".env") {
        return Some(if name == "Dockerfile" || name == "Makefile" { &SHELL } else { &DATA });
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())?;
    Some(match ext.as_str() {
        "rs" => &RUST,
        "go" => &GO,
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "mts" | "cts" => &JS,
        "py" | "pyi" => &PYTHON,
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "psm1" => &SHELL,
        "c" | "h" | "cc" | "cpp" | "hpp" | "cs" | "java" | "kt" | "kts" | "swift" | "scala" | "dart" | "php" | "m" => &C,
        "yml" | "yaml" | "toml" | "ini" | "conf" | "cfg" | "properties" | "env" | "tf" | "hcl" => &DATA,
        "json" | "jsonc" | "json5" => &JSON,
        "css" | "scss" | "less" => &CSS,
        "html" | "htm" | "xml" | "svg" | "vue" | "svelte" => &MARKUP,
        "sql" => &SQL,
        "rb" => &RUBY,
        "lua" => &LUA,
        _ => return None,
    })
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The tokens of one line (byte ranges, in order), starting in `state`,
/// and the state at its end.
pub fn scan(lang: &Lang, line: &str, mut state: State) -> (Vec<(Range<usize>, Token)>, State) {
    let mut out = Vec::new();
    let b = line.as_bytes();
    let mut i = 0;
    // Continue what the line above left open.
    match state {
        State::Block => {
            let end = lang.block.map(|(_, e)| e).unwrap_or("*/");
            match line.find(end) {
                Some(p) => {
                    out.push((0..p + end.len(), Token::Comment));
                    i = p + end.len();
                    state = State::Normal;
                }
                None => return (vec![(0..line.len(), Token::Comment)], State::Block),
            }
        }
        State::Str(d) => match line.find(d) {
            Some(p) => {
                out.push((0..p + d.len(), Token::String));
                i = p + d.len();
                state = State::Normal;
            }
            None => return (vec![(0..line.len(), Token::String)], state),
        },
        State::Normal => {}
    }
    while i < line.len() {
        let rest = &line[i..];
        if lang.line.iter().any(|l| rest.starts_with(l)) {
            out.push((i..line.len(), Token::Comment));
            return (out, State::Normal);
        }
        if let Some((open, close)) = lang.block.filter(|(o, _)| rest.starts_with(o)) {
            match rest[open.len()..].find(close) {
                Some(p) => {
                    let end = i + open.len() + p + close.len();
                    out.push((i..end, Token::Comment));
                    i = end;
                    continue;
                }
                None => {
                    out.push((i..line.len(), Token::Comment));
                    return (out, State::Block);
                }
            }
        }
        if let Some(d) = lang.multi.iter().find(|d| rest.starts_with(**d)) {
            match rest[d.len()..].find(d) {
                Some(p) => {
                    let end = i + d.len() + p + d.len();
                    out.push((i..end, Token::String));
                    i = end;
                    continue;
                }
                None => {
                    out.push((i..line.len(), Token::String));
                    return (out, State::Str(d));
                }
            }
        }
        let c = rest.chars().next().unwrap_or(' ');
        if lang.quotes.contains(&c) {
            let mut j = i + 1;
            while j < b.len() {
                if b[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if b[j] == c as u8 {
                    j += 1;
                    break;
                }
                j += 1;
            }
            // An escape may have stepped into a character: end on its edge.
            let mut j = j.min(line.len());
            while !line.is_char_boundary(j) {
                j += 1;
            }
            out.push((i..j, Token::String));
            i = j;
            continue;
        }
        if c.is_ascii_digit() {
            let prev_ident = i > 0 && line[..i].chars().next_back().is_some_and(is_ident);
            let len = rest.find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '.' || ch == '_')).unwrap_or(rest.len());
            if !prev_ident {
                out.push((i..i + len, Token::Number));
            }
            i += len;
            continue;
        }
        if is_ident(c) {
            let len = rest.find(|ch: char| !is_ident(ch)).unwrap_or(rest.len());
            let word = &rest[..len];
            let prev_ident = i > 0 && line[..i].chars().next_back().is_some_and(is_ident);
            if !prev_ident && lang.keywords.contains(&word) {
                out.push((i..i + len, Token::Keyword));
            }
            i += len;
            continue;
        }
        i += c.len_utf8();
    }
    (out, state)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds<'a>(lang: &Lang, line: &'a str, state: State) -> (Vec<(&'a str, Token)>, State) {
        let (t, s) = scan(lang, line, state);
        (t.into_iter().map(|(r, k)| (&line[r], k)).collect(), s)
    }

    #[test]
    fn rust_line() {
        let (t, s) = kinds(&RUST, r#"pub fn x() -> u8 { let s = "a\"b"; 42 } // done"#, State::Normal);
        assert_eq!(
            t,
            vec![
                ("pub", Token::Keyword),
                ("fn", Token::Keyword),
                ("let", Token::Keyword),
                (r#""a\"b""#, Token::String),
                ("42", Token::Number),
                ("// done", Token::Comment)
            ]
        );
        assert_eq!(s, State::Normal);
        // A keyword inside a name and a digit inside one are not tokens.
        assert!(kinds(&RUST, "letter u8x2", State::Normal).0.is_empty());
    }

    #[test]
    fn block_comments_and_strings_span_lines() {
        let (t, s) = kinds(&GO, "x := 1 /* start", State::Normal);
        assert_eq!(t.last(), Some(&("/* start", Token::Comment)));
        assert_eq!(s, State::Block);
        assert_eq!(kinds(&GO, "still", State::Block), (vec![("still", Token::Comment)], State::Block));
        let (t, s) = kinds(&GO, "end */ return", State::Block);
        assert_eq!(t, vec![("end */", Token::Comment), ("return", Token::Keyword)]);
        assert_eq!(s, State::Normal);
        let (_, s) = kinds(&PYTHON, r#"doc = """first"#, State::Normal);
        assert_eq!(s, State::Str("\"\"\""));
        let (t, s) = kinds(&PYTHON, r#"last""" if x"#, s);
        assert_eq!(t, vec![(r#"last""""#, Token::String), ("if", Token::Keyword)]);
        assert_eq!(s, State::Normal);
    }

    #[test]
    fn picks_a_language_by_name() {
        assert!(lang_for("src/main.rs").is_some());
        assert!(lang_for("a/b/App.TSX").is_some());
        assert!(lang_for("Dockerfile").is_some());
        assert!(lang_for("notes.txt").is_none());
        assert!(lang_for("README").is_none());
    }

    #[test]
    fn unterminated_and_wide_text_stay_in_bounds() {
        let (t, _) = scan(&JS, "const s = 'héllo", State::Normal);
        assert_eq!(t.last().unwrap().0.end, "const s = 'héllo".len());
        let (t, _) = scan(&C, "x = '\\", State::Normal);
        assert!(t.iter().all(|(r, _)| r.end <= 6));
    }
}
