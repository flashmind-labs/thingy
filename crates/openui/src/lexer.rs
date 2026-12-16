//! Tokens of OpenUI Lang.

use crate::value::js_parse_number;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Token {
    Newline,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Equals,
    True,
    False,
    Null,
    Eof,
    Str(String),
    Num(f64),
    /// A name starting lower case or with `_`.
    Ident(String),
    /// A name starting upper case.
    Type(String),
    /// `$name`, with its `$`.
    StateVar(String),
    /// `@Name`, without its `@`.
    At(String),
    Dot,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    EqEq,
    NotEq,
    Gt,
    Lt,
    GtEq,
    LtEq,
    And,
    Or,
    Not,
    Question,
}

impl Token {
    /// A token after which `-` subtracts rather than starting a negative number.
    fn ends_value(&self) -> bool {
        matches!(
            self,
            Token::Num(_)
                | Token::Str(_)
                | Token::Ident(_)
                | Token::Type(_)
                | Token::RParen
                | Token::RBracket
                | Token::True
                | Token::False
                | Token::Null
                | Token::StateVar(_)
                | Token::At(_)
        )
    }
}

fn is_word_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Splits source text into tokens, ending with [`Token::Eof`]. Characters
/// that start no token are skipped.
pub(crate) fn tokenize(src: &str) -> Vec<Token> {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut tokens = Vec::new();
    let mut i = 0;
    let at = |i: usize| bytes.get(i).copied();

    while i < n {
        while i < n && matches!(bytes[i], b' ' | b'\t' | b'\r') {
            i += 1;
        }

        if i >= n {
            break;
        }

        let c = bytes[i];
        let next = at(i + 1);

        let single = match c {
            b'\n' => Some(Token::Newline),
            b'(' => Some(Token::LParen),
            b')' => Some(Token::RParen),
            b'[' => Some(Token::LBracket),
            b']' => Some(Token::RBracket),
            b'{' => Some(Token::LBrace),
            b'}' => Some(Token::RBrace),
            b',' => Some(Token::Comma),
            b':' => Some(Token::Colon),
            b'.' => Some(Token::Dot),
            b'?' => Some(Token::Question),
            b'+' => Some(Token::Plus),
            b'*' => Some(Token::Star),
            b'%' => Some(Token::Percent),
            _ => None,
        };

        if let Some(token) = single {
            tokens.push(token);
            i += 1;
            continue;
        }

        let pair = match (c, next) {
            (b'=', Some(b'=')) => Some((Token::EqEq, 2)),
            (b'=', _) => Some((Token::Equals, 1)),
            (b'!', Some(b'=')) => Some((Token::NotEq, 2)),
            (b'!', _) => Some((Token::Not, 1)),
            (b'>', Some(b'=')) => Some((Token::GtEq, 2)),
            (b'>', _) => Some((Token::Gt, 1)),
            (b'<', Some(b'=')) => Some((Token::LtEq, 2)),
            (b'<', _) => Some((Token::Lt, 1)),
            (b'&', Some(b'&')) => Some((Token::And, 2)),
            (b'&', _) => Some((Token::And, 1)),
            (b'|', Some(b'|')) => Some((Token::Or, 2)),
            (b'|', _) => Some((Token::Or, 1)),
            _ => None,
        };

        if let Some((token, len)) = pair {
            tokens.push(token);
            i += len;
            continue;
        }

        if c == b'#' || (c == b'/' && next == Some(b'/')) {
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        if c == b'/' {
            tokens.push(Token::Slash);
            i += 1;
            continue;
        }

        if c == b'"' {
            let start = i;
            let mut closed = false;
            i += 1;

            while i < n {
                match bytes[i] {
                    b'\\' => i += 2,
                    b'"' => {
                        i += 1;
                        closed = true;
                        break;
                    }
                    _ => i += 1,
                }
            }

            i = i.min(n);
            let raw = &src[start..i];
            tokens.push(Token::Str(read_double_quoted(raw, closed)));
            continue;
        }

        if c == b'\'' {
            i += 1;
            let mut text = String::new();
            let rest = &src[i..];
            let mut chars = rest.char_indices();
            let mut end = rest.len();

            while let Some((offset, ch)) = chars.next() {
                match ch {
                    '\\' => {
                        if let Some((_, escaped)) = chars.next() {
                            text.push(match escaped {
                                'n' => '\n',
                                't' => '\t',
                                other => other,
                            });
                        }
                    }
                    '\'' => {
                        end = offset + 1;
                        break;
                    }
                    other => text.push(other),
                }
            }

            i += end;
            tokens.push(Token::Str(text));
            continue;
        }

        let digit_next = next.is_some_and(|b| b.is_ascii_digit());

        if c == b'-' && !(digit_next && !tokens.last().is_some_and(Token::ends_value)) {
            tokens.push(Token::Minus);
            i += 1;
            continue;
        }

        if c.is_ascii_digit() || (c == b'-' && digit_next) {
            let start = i;

            if bytes[i] == b'-' {
                i += 1;
            }

            while i < n && bytes[i].is_ascii_digit() {
                i += 1;
            }

            if at(i) == Some(b'.') && at(i + 1).is_some_and(|b| b.is_ascii_digit()) {
                i += 1;
                while i < n && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }

            if matches!(at(i), Some(b'e' | b'E')) {
                i += 1;
                if matches!(at(i), Some(b'+' | b'-')) {
                    i += 1;
                }
                while i < n && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }

            tokens.push(Token::Num(js_parse_number(&src[start..i])));
            continue;
        }

        if (c == b'$' || c == b'@') && next.is_some_and(is_word_start) {
            let start = i;
            i += 1;

            while i < n && is_word(bytes[i]) {
                i += 1;
            }

            tokens.push(if c == b'$' {
                Token::StateVar(src[start..i].into())
            } else {
                Token::At(src[start + 1..i].into())
            });
            continue;
        }

        if is_word_start(c) {
            let start = i;

            while i < n && is_word(bytes[i]) {
                i += 1;
            }

            let word = &src[start..i];
            tokens.push(match word {
                "true" => Token::True,
                "false" => Token::False,
                "null" => Token::Null,
                _ if c.is_ascii_uppercase() => Token::Type(word.into()),
                _ => Token::Ident(word.into()),
            });
            continue;
        }

        // Skip a character that starts no token, whole.
        i += src[i..].chars().next().map_or(1, char::len_utf8);
    }

    tokens.push(Token::Eof);
    tokens
}

/// A double-quoted string read as JSON, closed if it was not; text that is
/// not a JSON string loses its quotes and keeps the rest as written.
fn read_double_quoted(raw: &str, closed: bool) -> String {
    let json = if closed {
        raw.to_owned()
    } else {
        format!("{raw}\"")
    };

    if let Ok(text) = serde_json::from_str::<String>(&json) {
        return text;
    }

    let raw = raw.strip_prefix('"').unwrap_or(raw);
    raw.strip_suffix('"').unwrap_or(raw).to_owned()
}
