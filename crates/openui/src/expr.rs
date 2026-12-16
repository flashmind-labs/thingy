//! Expressions: a Pratt parser over one statement's tokens. It never fails:
//! a token it cannot use reads as `null`, and missing closers are assumed.

use crate::ast::{BinaryOp, Call, Node, UnaryOp};
use crate::lexer::Token;
use crate::schema::Builtin;
use crate::value::js_number_to_string;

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

fn binary(token: &Token) -> Option<(BinaryOp, u8)> {
    Some(match token {
        Token::Plus => (BinaryOp::Add, PREC_ADD),
        Token::Minus => (BinaryOp::Sub, PREC_ADD),
        Token::Star => (BinaryOp::Mul, PREC_MUL),
        Token::Slash => (BinaryOp::Div, PREC_MUL),
        Token::Percent => (BinaryOp::Rem, PREC_MUL),
        Token::EqEq => (BinaryOp::Eq, PREC_EQ),
        Token::NotEq => (BinaryOp::Ne, PREC_EQ),
        Token::Gt => (BinaryOp::Gt, PREC_CMP),
        Token::Lt => (BinaryOp::Lt, PREC_CMP),
        Token::GtEq => (BinaryOp::Ge, PREC_CMP),
        Token::LtEq => (BinaryOp::Le, PREC_CMP),
        Token::And => (BinaryOp::And, PREC_AND),
        Token::Or => (BinaryOp::Or, PREC_OR),
        _ => return None,
    })
}

fn infix_precedence(token: &Token) -> u8 {
    match token {
        Token::Question => PREC_TERNARY,
        Token::Dot | Token::LBracket => PREC_MEMBER,
        other => binary(other).map_or(0, |(_, prec)| prec),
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
            Token::StateVar(name) => {
                self.advance();

                if *self.cur() == Token::Equals {
                    self.advance();
                    return Node::Assign {
                        target: name,
                        value: Box::new(self.expr(0)),
                    };
                }

                Node::StateRef(name)
            }
            Token::Type(name) => {
                // A built-in written without `@` is a name, except `Action`.
                if *self.peek() == Token::LParen
                    && (Builtin::find(&name).is_none() || name == "Action")
                {
                    return Node::Call(self.call());
                }

                self.advance();
                Node::Ref(name)
            }
            Token::At(name) => {
                if *self.peek() == Token::LParen {
                    let mut call = self.call();
                    call.at = Builtin::find(&call.name).is_none();
                    return Node::Call(call);
                }

                self.advance();
                Node::Ref(name)
            }
            Token::Ident(name) => {
                self.advance();
                Node::Ref(name)
            }
            Token::Not => {
                self.advance();
                Node::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(self.expr(PREC_UNARY)),
                }
            }
            Token::Minus => {
                self.advance();
                Node::Unary {
                    op: UnaryOp::Neg,
                    operand: Box::new(self.expr(PREC_UNARY)),
                }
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
        let token = self.cur().clone();

        if let Some((op, prec)) = binary(&token) {
            self.advance();
            return Node::Binary {
                op,
                left: Box::new(left),
                right: Box::new(self.expr(prec)),
            };
        }

        match token {
            Token::Question => {
                self.advance();
                let then = self.expr(0);
                self.eat(&Token::Colon);
                let otherwise = self.expr(0);
                Node::Ternary {
                    cond: Box::new(left),
                    then: Box::new(then),
                    otherwise: Box::new(otherwise),
                }
            }
            Token::Dot => {
                self.advance();
                let field = self.key();
                Node::Member {
                    object: Box::new(left),
                    field,
                }
            }
            Token::LBracket => {
                self.advance();
                let index = self.expr(0);
                self.eat(&Token::RBracket);
                Node::Index {
                    object: Box::new(left),
                    index: Box::new(index),
                }
            }
            _ => left,
        }
    }

    /// A member name or object key: a name, text, a number or a `$name`
    /// without its `$`; anything else reads as `?`.
    fn key(&mut self) -> String {
        match self.advance() {
            Token::Ident(name) | Token::Type(name) | Token::Str(name) => name,
            Token::Num(n) => js_number_to_string(n),
            Token::StateVar(name) => name.trim_start_matches('$').to_owned(),
            _ => "?".into(),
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
            ..Call::default()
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
        let mut entries = Vec::new();

        while !self.at_end_or(&Token::RBrace) {
            let key = self.key();
            self.eat(&Token::Colon);
            entries.push((key, self.expr(0)));
            self.eat(&Token::Comma);
        }

        self.eat(&Token::RBrace);
        Node::Object(entries)
    }
}
