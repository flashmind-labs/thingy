//! Expressions: a Pratt parser over one statement's tokens. It never fails:
//! a token it cannot use reads as `null`, and missing closers are assumed.

use crate::ast::{Call, Node};
use crate::lexer::Token;
use crate::schema::is_builtin;

const PREC_TERNARY: u8 = 1;
const PREC_OR: u8 = 2;
const PREC_AND: u8 = 3;
const PREC_EQ: u8 = 4;
const PREC_CMP: u8 = 5;
const PREC_ADD: u8 = 6;
const PREC_MUL: u8 = 7;
const PREC_UNARY: u8 = 8;
const PREC_MEMBER: u8 = 9;

static EOF: Token = Token::Eof;

/// Parses a statement's expression.
pub(crate) fn parse_expression(tokens: &[Token]) -> Node {
    Parser { tokens, pos: 0 }.expr(0)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

/// The precedence of a binary operator.
fn binary(token: &Token) -> Option<u8> {
    Some(match token {
        Token::Plus | Token::Minus => PREC_ADD,
        Token::Star | Token::Slash | Token::Percent => PREC_MUL,
        Token::EqEq | Token::NotEq => PREC_EQ,
        Token::Gt | Token::Lt | Token::GtEq | Token::LtEq => PREC_CMP,
        Token::And => PREC_AND,
        Token::Or => PREC_OR,
        _ => return None,
    })
}

fn infix_precedence(token: &Token) -> u8 {
    match token {
        Token::Question => PREC_TERNARY,
        Token::Dot | Token::LBracket => PREC_MEMBER,
        other => binary(other).unwrap_or(0),
    }
}

impl Parser<'_> {
    fn cur(&self) -> &Token {
        self.tokens.get(self.pos).unwrap_or(&EOF)
    }

    fn peek(&self) -> &Token {
        self.tokens.get(self.pos + 1).unwrap_or(&EOF)
    }

    fn advance(&mut self) -> Token {
        let token = self.cur().clone();
        self.pos += 1;
        token
    }

    fn eat(&mut self, token: &Token) {
        if self.cur() == token {
            self.pos += 1;
        }
    }

    fn at_end_or(&self, closer: &Token) -> bool {
        let cur = self.cur();
        cur == closer || *cur == Token::Eof
    }

    fn expr(&mut self, min: u8) -> Node {
        let mut left = self.prefix();

        while infix_precedence(self.cur()) > min {
            left = self.infix(left);
        }

        left
    }

    fn prefix(&mut self) -> Node {
        match self.cur().clone() {
            Token::Str(text) => {
                self.advance();
                Node::Str(text)
            }
            Token::Num(n) => {
                self.advance();
                Node::Num(n)
            }
            Token::True => {
                self.advance();
                Node::Bool(true)
            }
            Token::False => {
                self.advance();
                Node::Bool(false)
            }
            Token::Null => {
                self.advance();
                Node::Null
            }
            Token::LBracket => self.array(),
            Token::LBrace => self.object(),
            Token::StateVar(_) => {
                self.advance();

                if *self.cur() != Token::Equals {
                    return Node::Runtime(Vec::new());
                }

                self.advance();
                Node::Runtime(vec![self.expr(0)])
            }
            Token::Type(name) => {
                // A built-in written without `@` is a name, except `Action`.
                if *self.peek() == Token::LParen && (!is_builtin(&name) || name == "Action") {
                    return Node::Call(self.call());
                }

                self.advance();
                Node::Ref(name)
            }
            Token::At(name) => {
                if *self.peek() == Token::LParen {
                    let mut call = self.call();
                    call.at = !is_builtin(&call.name);
                    return Node::Call(call);
                }

                self.advance();
                Node::Ref(name)
            }
            Token::Ident(name) => {
                self.advance();
                Node::Ref(name)
            }
            Token::Not | Token::Minus => {
                self.advance();
                Node::Runtime(vec![self.expr(PREC_UNARY)])
            }
            Token::LParen => {
                self.advance();
                let inner = self.expr(0);
                self.eat(&Token::RParen);
                inner
            }
            _ => {
                self.advance();
                Node::Null
            }
        }
    }

    fn infix(&mut self, left: Node) -> Node {
        let token = self.advance();

        if let Some(prec) = binary(&token) {
            return Node::Runtime(vec![left, self.expr(prec)]);
        }

        match token {
            Token::Question => {
                let then = self.expr(0);
                self.eat(&Token::Colon);
                Node::Runtime(vec![left, then, self.expr(0)])
            }
            Token::Dot => {
                // The member's name.
                self.advance();
                Node::Runtime(vec![left])
            }
            Token::LBracket => {
                let index = self.expr(0);
                self.eat(&Token::RBracket);
                Node::Runtime(vec![left, index])
            }
            _ => left,
        }
    }

    /// `Name(arg, ...)`.
    fn call(&mut self) -> Call {
        let name = match self.advance() {
            Token::Type(name) | Token::At(name) => name,
            _ => String::new(),
        };
        self.eat(&Token::LParen);
        let mut args = Vec::new();

        while !self.at_end_or(&Token::RParen) {
            args.push(self.expr(0));
            self.eat(&Token::Comma);
        }

        self.eat(&Token::RParen);
        Call {
            name,
            args,
            at: false,
        }
    }

    /// `[item, ...]`.
    fn array(&mut self) -> Node {
        self.advance();
        let mut items = Vec::new();

        while !self.at_end_or(&Token::RBracket) {
            items.push(self.expr(0));
            self.eat(&Token::Comma);
        }

        self.eat(&Token::RBracket);
        Node::Array(items)
    }

    /// `{key: value, ...}`.
    fn object(&mut self) -> Node {
        self.advance();
        let mut fields = Vec::new();

        while !self.at_end_or(&Token::RBrace) {
            let key = match self.advance() {
                Token::Ident(key) | Token::Type(key) | Token::Str(key) => key,
                Token::Num(key) => key.to_string(),
                _ => String::new(),
            };
            self.eat(&Token::Colon);
            fields.push((key, self.expr(0)));
            self.eat(&Token::Comma);
        }

        self.eat(&Token::RBrace);
        Node::Object(fields)
    }
}
