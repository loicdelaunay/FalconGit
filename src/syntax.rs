//! Tiny, fast, line-based syntax highlighter for the diff / blame views.
//!
//! It is intentionally simple (one line at a time, no parser): keywords,
//! strings, numbers, comments, types and function calls for the most common
//! languages, which is what a diff viewer needs.

use egui::Color32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    CLike,
    Rust,
    Python,
    Shell,
    Ruby,
    Sql,
    Markup,
    Css,
    Data,
    Plain,
}

pub fn lang_for(path: &str) -> Lang {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let ext = name.rsplit_once('.').map(|x| x.1.to_string()).unwrap_or_default();
    match ext.as_str() {
        "rs" => Lang::Rust,
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "cs" | "java" | "kt" | "kts" | "scala" | "go" | "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx"
        | "swift" | "dart" | "php" | "m" | "mm" | "groovy" | "gradle" | "vue" | "svelte" | "proto" | "zig" | "v" | "glsl" | "hlsl" | "shader" | "fx"
        | "razor" | "cshtml" | "sol" => Lang::CLike,
        "py" | "pyw" | "pyi" | "gd" => Lang::Python,
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "psm1" | "bat" | "cmd" | "mk" | "dockerfile" | "env" | "ini" | "cfg" | "conf" | "properties" | "toml"
        | "gitignore" | "gitattributes" | "editorconfig" | "yml" | "yaml" | "r" | "pl" => Lang::Shell,
        "rb" | "rake" | "gemspec" | "lua" | "ex" | "exs" | "erl" | "hs" | "elm" | "clj" | "nim" | "cr" | "jl" => Lang::Ruby,
        "sql" | "psql" | "mysql" => Lang::Sql,
        "html" | "htm" | "xml" | "xaml" | "svg" | "csproj" | "props" | "targets" | "plist" | "xsl" | "resx" | "vcxproj" | "config" => Lang::Markup,
        "css" | "scss" | "sass" | "less" => Lang::Css,
        "json" | "jsonc" | "json5" | "lock" | "md" | "markdown" | "csv" => Lang::Data,
        _ => {
            if name == "makefile" || name == "dockerfile" || name == "cmakelists.txt" {
                Lang::Shell
            } else {
                Lang::Plain
            }
        }
    }
}

const KEYWORDS: &[&str] = &[
    // shared C-like / Rust / JS / C# / Java / Go / Kotlin / Swift / PHP
    "abstract", "as", "async", "await", "base", "break", "case", "catch", "class", "const", "continue", "crate", "default", "defer", "delete",
    "do", "dyn", "else", "enum", "export", "extends", "extern", "false", "final", "finally", "fn", "for", "foreach", "from", "func", "function",
    "get", "go", "goto", "if", "impl", "implements", "import", "in", "init", "interface", "internal", "is", "let", "loop", "match", "mod",
    "module", "move", "mut", "namespace", "new", "nil", "null", "object", "of", "operator", "override", "package", "private", "protected",
    "pub", "public", "readonly", "record", "ref", "return", "sealed", "select", "self", "Self", "set", "static", "struct", "super", "switch",
    "this", "throw", "throws", "trait", "true", "try", "type", "typeof", "unsafe", "use", "using", "val", "var", "virtual", "void", "volatile",
    "where", "while", "with", "yield", "fun", "when", "lateinit", "data", "inline", "template", "typename", "auto", "constexpr", "noexcept",
    "None", "True", "False", "def", "elif", "except", "lambda", "pass", "raise", "global", "nonlocal", "and", "or", "not", "del", "assert",
    "then", "fi", "esac", "done", "echo", "local", "unless", "until", "begin", "end", "require", "puts", "nameof", "out", "params", "event",
    "delegate", "partial", "implicit", "explicit", "checked", "fixed", "lock", "sizeof", "stackalloc", "unchecked", "undefined", "instanceof",
    "declare", "keyof", "satisfies", "debugger", "chan", "map", "range", "fallthrough", "guard", "inout", "some", "any", "echo",
];

const TYPES: &[&str] = &[
    "int", "uint", "long", "ulong", "short", "ushort", "byte", "sbyte", "char", "bool", "boolean", "float", "double", "decimal", "string",
    "str", "String", "usize", "isize", "u8", "u16", "u32", "u64", "u128", "i8", "i16", "i32", "i64", "i128", "f32", "f64", "Vec", "Option",
    "Result", "Box", "Some", "Ok", "Err", "number", "unknown", "never", "object", "dynamic", "List", "Dictionary", "Task", "Array", "Map",
    "Set", "Promise", "size_t", "int32_t", "int64_t", "uint8_t", "uint32_t", "uint64_t",
];

const SQL: &[&str] = &[
    "select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create", "table", "alter", "drop", "index", "join",
    "left", "right", "inner", "outer", "on", "group", "by", "order", "having", "limit", "offset", "and", "or", "not", "null", "is", "as",
    "distinct", "union", "all", "primary", "key", "foreign", "references", "default", "exists", "in", "like", "between", "case", "when",
    "then", "else", "end", "begin", "commit", "rollback", "view", "trigger", "returns", "return", "function", "procedure", "declare",
];

#[derive(Clone, Copy)]
struct Theme {
    text: Color32,
    keyword: Color32,
    control: Color32,
    string: Color32,
    number: Color32,
    comment: Color32,
    ty: Color32,
    func: Color32,
    tag: Color32,
    attr: Color32,
}

fn theme(dark: bool) -> Theme {
    if dark {
        Theme {
            text: Color32::from_rgb(0xd4, 0xd4, 0xd4),
            keyword: Color32::from_rgb(0x56, 0x9c, 0xd6),
            control: Color32::from_rgb(0xc5, 0x86, 0xc0),
            string: Color32::from_rgb(0xce, 0x91, 0x78),
            number: Color32::from_rgb(0xb5, 0xce, 0xa8),
            comment: Color32::from_rgb(0x6a, 0x99, 0x55),
            ty: Color32::from_rgb(0x4e, 0xc9, 0xb0),
            func: Color32::from_rgb(0xdc, 0xdc, 0xaa),
            tag: Color32::from_rgb(0x56, 0x9c, 0xd6),
            attr: Color32::from_rgb(0x9c, 0xdc, 0xfe),
        }
    } else {
        Theme {
            text: Color32::from_rgb(0x1f, 0x23, 0x28),
            keyword: Color32::from_rgb(0x00, 0x00, 0xff),
            control: Color32::from_rgb(0xaf, 0x00, 0xdb),
            string: Color32::from_rgb(0xa3, 0x15, 0x15),
            number: Color32::from_rgb(0x09, 0x86, 0x58),
            comment: Color32::from_rgb(0x00, 0x80, 0x00),
            ty: Color32::from_rgb(0x26, 0x7f, 0x99),
            func: Color32::from_rgb(0x79, 0x5e, 0x26),
            tag: Color32::from_rgb(0x80, 0x00, 0x00),
            attr: Color32::from_rgb(0xe5, 0x00, 0x00),
        }
    }
}

const CONTROL: &[&str] = &[
    "if", "else", "elif", "for", "foreach", "while", "loop", "do", "return", "break", "continue", "match", "switch", "case", "default", "try",
    "catch", "finally", "throw", "await", "yield", "goto", "when", "then", "fi", "esac", "done", "unless", "until", "raise", "except", "with",
];

/// Returns (byte start, byte end, colour) spans covering `line`.
pub fn highlight(line: &str, lang: Lang, dark: bool) -> Vec<(usize, usize, Color32)> {
    let th = theme(dark);
    let mut out: Vec<(usize, usize, Color32)> = Vec::new();
    if lang == Lang::Plain || line.len() > 4000 {
        return vec![(0, line.len(), th.text)];
    }
    let b = line.as_bytes();
    let n = b.len();
    let trimmed = line.trim_start();
    let lead = n - trimmed.len();
    // whole-line comments (also continuation lines of block comments)
    let line_comment = match lang {
        Lang::Python | Lang::Shell | Lang::Ruby => trimmed.starts_with('#') && !trimmed.starts_with("#!") || trimmed.starts_with("--") && lang == Lang::Ruby,
        Lang::Sql => trimmed.starts_with("--"),
        Lang::CLike | Lang::Rust | Lang::Css => {
            trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with("* ") || trimmed == "*" || trimmed.starts_with("*/")
        }
        Lang::Markup => trimmed.starts_with("<!--"),
        _ => false,
    };
    if line_comment {
        return vec![(0, lead, th.text), (lead, n, th.comment)];
    }
    let mut i = 0;
    let push = |out: &mut Vec<(usize, usize, Color32)>, s: usize, e: usize, c: Color32| {
        if e > s {
            out.push((s, e, c));
        }
    };
    let is_ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80;
    let mut plain_start = 0;
    while i < n {
        let c = b[i];
        // comments in the middle of a line
        let comment_start = match lang {
            Lang::CLike | Lang::Rust | Lang::Css => c == b'/' && i + 1 < n && (b[i + 1] == b'/' || b[i + 1] == b'*'),
            Lang::Python | Lang::Shell | Lang::Ruby => c == b'#' && (i == 0 || b[i - 1].is_ascii_whitespace()),
            Lang::Sql => c == b'-' && i + 1 < n && b[i + 1] == b'-',
            Lang::Markup => line[i..].starts_with("<!--"),
            _ => false,
        };
        if comment_start {
            push(&mut out, plain_start, i, th.text);
            if lang != Lang::Markup && c == b'/' && b[i + 1] == b'*' {
                if let Some(end) = line[i + 2..].find("*/") {
                    let e = i + 2 + end + 2;
                    push(&mut out, i, e, th.comment);
                    i = e;
                    plain_start = i;
                    continue;
                }
            }
            push(&mut out, i, n, th.comment);
            return out;
        }
        // strings
        if c == b'"' || c == b'\'' || c == b'`' {
            // Rust lifetimes / char literals: 'a without closing quote nearby
            if c == b'\'' && lang == Lang::Rust && !(i + 2 < n && (b[i + 2] == b'\'' || b[i + 1] == b'\\')) {
                i += 1;
                continue;
            }
            if lang == Lang::Markup && c != b'"' && c != b'\'' {
                i += 1;
                continue;
            }
            push(&mut out, plain_start, i, th.text);
            let q = c;
            let mut j = i + 1;
            while j < n {
                if b[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if b[j] == q {
                    j += 1;
                    break;
                }
                j += 1;
            }
            let j = j.min(n);
            push(&mut out, i, j, th.string);
            i = j;
            plain_start = i;
            continue;
        }
        // markup tags
        if lang == Lang::Markup && c == b'<' {
            push(&mut out, plain_start, i, th.text);
            let mut j = i + 1;
            if j < n && (b[j] == b'/' || b[j] == b'?' || b[j] == b'!') {
                j += 1;
            }
            while j < n && (is_ident(b[j]) || b[j] == b':' || b[j] == b'-' || b[j] == b'.') {
                j += 1;
            }
            push(&mut out, i, j, th.tag);
            i = j;
            plain_start = i;
            continue;
        }
        // numbers
        if c.is_ascii_digit() && (i == 0 || !is_ident(b[i - 1])) {
            push(&mut out, plain_start, i, th.text);
            let mut j = i;
            while j < n && (b[j].is_ascii_alphanumeric() || b[j] == b'.' || b[j] == b'_') {
                j += 1;
            }
            push(&mut out, i, j, th.number);
            i = j;
            plain_start = i;
            continue;
        }
        // identifiers / keywords
        if is_ident(c) && (i == 0 || !is_ident(b[i - 1])) {
            let mut j = i;
            while j < n && is_ident(b[j]) {
                j += 1;
            }
            if !line.is_char_boundary(i) || !line.is_char_boundary(j) {
                i = j;
                continue;
            }
            let word = &line[i..j];
            let color = match lang {
                Lang::Data | Lang::Css => {
                    if lang == Lang::Css && j < n && b[j] == b':' {
                        Some(th.attr)
                    } else if matches!(word, "true" | "false" | "null") {
                        Some(th.keyword)
                    } else {
                        None
                    }
                }
                Lang::Markup => {
                    if j < n && b[j] == b'=' {
                        Some(th.attr)
                    } else {
                        None
                    }
                }
                Lang::Sql => {
                    if SQL.contains(&word.to_lowercase().as_str()) {
                        Some(th.keyword)
                    } else {
                        None
                    }
                }
                _ => {
                    if CONTROL.contains(&word) {
                        Some(th.control)
                    } else if KEYWORDS.contains(&word) {
                        Some(th.keyword)
                    } else if TYPES.contains(&word) {
                        Some(th.ty)
                    } else if j < n && (b[j] == b'(' || (b[j] == b'!' && lang == Lang::Rust)) {
                        Some(th.func)
                    } else if word.chars().next().map(|ch| ch.is_uppercase()).unwrap_or(false) && word.chars().any(|ch| ch.is_lowercase()) {
                        Some(th.ty)
                    } else {
                        None
                    }
                }
            };
            if let Some(col) = color {
                push(&mut out, plain_start, i, th.text);
                push(&mut out, i, j, col);
                plain_start = j;
            }
            i = j;
            continue;
        }
        // shell / php variables
        if c == b'$' && matches!(lang, Lang::Shell | Lang::CLike) && i + 1 < n && (is_ident(b[i + 1]) || b[i + 1] == b'{') {
            push(&mut out, plain_start, i, th.text);
            let mut j = i + 1;
            while j < n && (is_ident(b[j]) || b[j] == b'{' || b[j] == b'}') {
                j += 1;
            }
            push(&mut out, i, j, th.attr);
            i = j;
            plain_start = i;
            continue;
        }
        // JSON keys: "key":
        i += 1;
    }
    push(&mut out, plain_start, n, th.text);
    // JSON / YAML keys
    if matches!(lang, Lang::Data | Lang::Shell) {
        for span in out.iter_mut() {
            if span.2 == th.string && line[span.1..].trim_start().starts_with(':') {
                span.2 = th.attr;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spans_cover_line() {
        for (line, lang) in [
            ("let x = foo(\"bar\", 42); // hi", Lang::Rust),
            ("builder.Services.AddScoped<ItemDiscordModule>();", Lang::CLike),
            ("def f(a): return 'x'  # c", Lang::Python),
            ("<div class=\"a\">héllo</div>", Lang::Markup),
            ("SELECT * FROM t WHERE id = 3", Lang::Sql),
        ] {
            let s = highlight(line, lang, true);
            let mut pos = 0;
            for (a, b, _) in &s {
                assert_eq!(*a, pos, "{line}");
                pos = *b;
            }
            assert_eq!(pos, line.len());
        }
        assert_eq!(lang_for("src/main.rs"), Lang::Rust);
        assert_eq!(lang_for("a/Program.cs"), Lang::CLike);
    }
}
