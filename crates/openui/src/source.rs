//! From reply text to statements: the program out of its code fences, line
//! comments dropped, unclosed strings and brackets closed for a block still
//! streaming, and the tokens cut into `id = expression` statements.

use crate::lexer::Token;
use crate::value::is_js_space;

/// A statement's name and the tokens of its expression.
#[derive(Debug, Clone)]
pub(crate) struct RawStatement {
    pub id: String,
    /// Named with a `$`: it declares a variable.
    pub state: bool,
    pub tokens: Vec<Token>,
}

/// The program in a reply: fences and comments stripped, trimmed.
pub(crate) fn preprocess(input: &str) -> String {
    let stripped = strip_comments(&strip_fences(js_trim(input)));
    js_trim(&stripped).to_owned()
}

pub(crate) fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether text starts a statement: optional space, then `name =` or `$name =`, not `==`.
fn starts_statement(text: &str) -> bool {
    let rest = text.trim_start_matches(is_js_space);
    let rest = rest.strip_prefix('$').unwrap_or(rest);

    if !rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        return false;
    }

    let rest = rest
        .trim_start_matches(is_word)
        .trim_start_matches(is_js_space);
    rest.starts_with('=') && !rest[1..].starts_with('=')
}

/// A fence line: "```", an optional tag, and the rest of the line.
fn fence_line(line: &str) -> Option<(&str, &str)> {
    let rest = line.trim_start_matches([' ', '\t']).strip_prefix("```")?;
    let rest = rest.trim_start_matches([' ', '\t']);
    let tag_len = rest
        .find(|c: char| !(is_word(c) || matches!(c, '.' | '+' | '-')))
        .unwrap_or(rest.len());
    let (tag, rest) = rest.split_at(tag_len);
    let rest = rest.strip_suffix('\r').unwrap_or(rest);
    Some((tag, rest.trim_matches([' ', '\t'])))
}

/// Code on a fence opener's line, or none.
fn opener_code(tag: &str, rest: &str) -> Option<String> {
    if starts_statement(rest) {
        return Some(rest.to_owned());
    }

    if !tag.is_empty() && rest.starts_with('=') && !rest[1..].starts_with('=') {
        return Some(format!("{tag} {rest}"));
    }

    None
}

/// String and bracket state across lines of code.
#[derive(Default)]
struct CodeScan {
    open: bool,
    depth: usize,
}

impl CodeScan {
    fn scan(&mut self, line: &str) {
        let mut chars = line.chars();

        while let Some(c) = chars.next() {
            if self.open {
                match c {
                    '\\' => {
                        chars.next();
                    }
                    '"' => self.open = false,
                    _ => {}
                }
            } else {
                match c {
                    '"' => self.open = true,
                    '(' | '[' | '{' => self.depth += 1,
                    ')' | ']' | '}' => self.depth = self.depth.saturating_sub(1),
                    _ => {}
                }
            }
        }
    }
}

/// Whether a block's first code line, after blank and comment lines, starts a statement.
fn starts_program(block: &str) -> bool {
    let mut rest = block;

    loop {
        let trimmed = rest.trim_start_matches(is_js_space);
        let is_comment = trimmed.starts_with("//") || trimmed.starts_with('#');

        match (is_comment, trimmed.find('\n')) {
            (true, Some(newline)) => rest = &trimmed[newline + 1..],
            _ => break,
        }
    }

    starts_statement(rest)
}

/// The program from markdown code fences, or the input when no fence holds one.
fn strip_fences(input: &str) -> String {
    if !input.contains("```") {
        return input.to_owned();
    }

    let mut blocks: Vec<String> = Vec::new();
    let mut outside: Vec<&str> = Vec::new();
    let mut body: Option<Vec<String>> = None;
    let mut script = false;
    let mut scan = CodeScan::default();

    for line in input.split('\n') {
        let fence = if scan.open { None } else { fence_line(line) };

        let Some((tag, rest)) = fence else {
            if script {
                continue;
            }

            let in_body = body.is_some();
            match &mut body {
                Some(lines) => lines.push(line.to_owned()),
                None => outside.push(line),
            }

            if scan.open || scan.depth > 0 || in_body || starts_statement(line) {
                scan.scan(line);
            }
            continue;
        };

        scan.depth = 0;

        if let Some(lines) = body.take() {
            if !script {
                blocks.push(lines.join("\n"));
            }
            script = false;
            continue;
        }

        if rest.contains("```") {
            continue;
        }

        let code = opener_code(tag, rest);
        script = tag.eq_ignore_ascii_case("openui-js");
        body = Some(code.into_iter().collect());
    }

    if let Some(lines) = body
        && !script
    {
        blocks.push(lines.join("\n"));
    }

    if blocks.iter().any(|block| starts_program(block)) {
        return blocks.join("\n");
    }

    if outside.iter().any(|line| starts_statement(line))
        || blocks.iter().all(|block| js_trim(block).is_empty())
    {
        outside.join("\n")
    } else {
        blocks.join("\n")
    }
}

/// Drops `//` and `#` line comments outside strings. A string left open at
/// the end of a line stays open on the next.
fn strip_comments(input: &str) -> String {
    let mut quote: Option<char> = None;
    let mut lines = Vec::new();

    for line in input.split('\n') {
        let mut kept = line;
        let mut chars = line.char_indices().peekable();

        while let Some((at, c)) = chars.next() {
            if let Some(open) = quote {
                if c == '\\' && chars.peek().is_some() {
                    chars.next();
                } else if c == open {
                    quote = None;
                }
                continue;
            }

            match c {
                '"' | '\'' => quote = Some(c),
                '/' if line[at + 1..].starts_with('/') => {
                    kept = line[..at].trim_end_matches(is_js_space);
                    break;
                }
                '#' => {
                    kept = line[..at].trim_end_matches(is_js_space);
                    break;
                }
                _ => {}
            }
        }

        lines.push(kept);
    }

    lines.join("\n")
}

/// Closes an unclosed string and brackets, so a block still streaming in
/// parses. Returns the text and whether anything was closed.
pub(crate) fn auto_close(input: &str) -> (String, bool) {
    let mut stack = Vec::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for c in input.chars() {
        if escaped {
            escaped = false;
            continue;
        }

        if c == '\\' && quote.is_some() {
            escaped = true;
            continue;
        }

        if let Some(open) = quote {
            if c == open {
                quote = None;
            }
            continue;
        }

        match c {
            '"' | '\'' => quote = Some(c),
            '(' | '[' | '{' => stack.push(c),
            ')' if stack.last() == Some(&'(') => {
                stack.pop();
            }
            ']' if stack.last() == Some(&'[') => {
                stack.pop();
            }
            '}' if stack.last() == Some(&'{') => {
                stack.pop();
            }
            _ => {}
        }
    }

    if quote.is_none() && stack.is_empty() {
        return (input.to_owned(), false);
    }

    let mut out = input.to_owned();

    if let Some(open) = quote {
        if escaped {
            out.push('\\');
        }
        out.push(open);
    }

    for open in stack.iter().rev() {
        out.push(match open {
            '(' => ')',
            '[' => ']',
            _ => '}',
        });
    }

    (out, true)
}

/// Cuts tokens into statements at newlines outside brackets. A line that
/// continues a ternary (`? a` or `: b`) belongs to the statement above, and
/// lines without `name =` are skipped.
pub(crate) fn split(tokens: &[Token]) -> Vec<RawStatement> {
    let mut statements = Vec::new();
    let mut pos = 0;
    let kind = |pos: usize| tokens.get(pos).unwrap_or(&Token::Eof);
    let skip_line = |mut pos: usize| {
        while !matches!(kind(pos), Token::Newline | Token::Eof) {
            pos += 1;
        }
        pos
    };

    while pos < tokens.len() {
        while *kind(pos) == Token::Newline {
            pos += 1;
        }

        if pos >= tokens.len() || *kind(pos) == Token::Eof {
            break;
        }

        let (id, state) = match kind(pos) {
            Token::Ident(name) | Token::Type(name) => (name.clone(), false),
            Token::StateVar(name) => (name.clone(), true),
            _ => {
                pos = skip_line(pos);
                continue;
            }
        };
        pos += 1;

        if *kind(pos) != Token::Equals {
            pos = skip_line(pos);
            continue;
        }
        pos += 1;

        let mut expr = Vec::new();
        let mut depth: i32 = 0;
        let mut ternary: i32 = 0;

        while pos < tokens.len() && *kind(pos) != Token::Eof {
            let token = kind(pos);

            if *token == Token::Newline {
                if depth <= 0 && ternary <= 0 {
                    let mut peek = pos + 1;
                    while *kind(peek) == Token::Newline {
                        peek += 1;
                    }

                    let continues = match kind(peek) {
                        Token::Question => true,
                        Token::Colon => ternary > 0,
                        _ => false,
                    };

                    if !continues {
                        break;
                    }
                }

                pos += 1;
                continue;
            }

            match token {
                Token::LParen | Token::LBracket | Token::LBrace => depth += 1,
                Token::RParen | Token::RBracket | Token::RBrace if depth > 0 => depth -= 1,
                Token::Question if depth == 0 => ternary += 1,
                Token::Colon if depth == 0 && ternary > 0 => ternary -= 1,
                _ => {}
            }

            expr.push(token.clone());
            pos += 1;
        }

        if !expr.is_empty() {
            statements.push(RawStatement {
                id,
                state,
                tokens: expr,
            });
        }
    }

    statements
}

#[cfg(test)]
#[path = "tests/source.rs"]
mod tests;
