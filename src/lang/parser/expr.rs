// Copyright (c) 2026 the Sarita project authors

//! Expressions, by precedence climbing (see [`BinaryOp::precedence`]).

use std::collections::BTreeMap;

use super::{MAX_EXPRESSION_DEPTH, MAX_EXPRESSION_NESTING, Parser};
use crate::lang::ast::{BinaryOp, Expr, Literal, TypeName, UnaryOp, VarPath};
use crate::lang::error::{Position, SyntaxError, SyntaxErrorKind};
use crate::lang::token::{Keyword, TokenKind};

/// An expression and the depth of its tree.
struct Node {
    expr: Expr,
    depth: usize,
}

impl Parser<'_> {
    /// One expression.
    pub(super) fn expression(&mut self) -> Result<Expr, SyntaxError> {
        self.binary(1).map(|node| node.expr)
    }

    fn binary(&mut self, min_precedence: u8) -> Result<Node, SyntaxError> {
        let mut left = self.unary()?;
        while let Some(op) = self
            .binary_op()
            .filter(|op| op.precedence() >= min_precedence)
        {
            let position = self.position();
            self.advance();
            let right = self.binary(op.precedence() + 1)?;
            let depth = self.checked_depth(position, left.depth.max(right.depth))?;
            left = Node {
                expr: Expr::binary(op, left.expr, right.expr),
                depth,
            };
        }
        Ok(left)
    }

    /// The binary operator at the next token; `contains` and `matches` are contextual words, not keywords.
    fn binary_op(&self) -> Option<BinaryOp> {
        Some(match self.peek() {
            TokenKind::OrOr => BinaryOp::Or,
            TokenKind::AndAnd => BinaryOp::And,
            TokenKind::EqualEqual => BinaryOp::Equal,
            TokenKind::NotEqual => BinaryOp::NotEqual,
            TokenKind::Identifier(word) if word == "contains" => BinaryOp::Contains,
            TokenKind::Identifier(word) if word == "matches" => BinaryOp::Matches,
            TokenKind::Less => BinaryOp::Less,
            TokenKind::LessEqual => BinaryOp::LessEqual,
            TokenKind::Greater => BinaryOp::Greater,
            TokenKind::GreaterEqual => BinaryOp::GreaterEqual,
            TokenKind::Plus => BinaryOp::Add,
            TokenKind::Minus => BinaryOp::Subtract,
            TokenKind::Star => BinaryOp::Multiply,
            TokenKind::Slash => BinaryOp::Divide,
            TokenKind::Percent => BinaryOp::Modulo,
            _ => return None,
        })
    }

    /// `depth + 1` if that is within the limit.
    fn checked_depth(&self, position: Position, depth: usize) -> Result<usize, SyntaxError> {
        let depth = depth + 1;
        if depth > MAX_EXPRESSION_DEPTH {
            return Err(self.too_deep(position, MAX_EXPRESSION_DEPTH));
        }
        Ok(depth)
    }

    fn too_deep(&self, position: Position, limit: usize) -> SyntaxError {
        self.error_at(
            position,
            SyntaxErrorKind::TooDeep {
                what: "expression",
                limit,
            },
        )
    }

    /// Runs `body` one expression level deeper (parentheses, prefix operators, arrays, objects, calls).
    fn nested<T>(
        &mut self,
        body: impl FnOnce(&mut Self) -> Result<T, SyntaxError>,
    ) -> Result<T, SyntaxError> {
        if self.expression_nesting >= MAX_EXPRESSION_NESTING {
            return Err(self.too_deep(self.position(), MAX_EXPRESSION_NESTING));
        }
        self.expression_nesting += 1;
        let result = body(self);
        self.expression_nesting -= 1;
        result
    }

    fn unary(&mut self) -> Result<Node, SyntaxError> {
        let op = match self.peek() {
            TokenKind::Bang | TokenKind::Keyword(Keyword::Not) => UnaryOp::Not,
            TokenKind::Minus => UnaryOp::Negate,
            _ => return self.primary(),
        };
        let position = self.position();
        self.advance();
        let operand = self.nested(Self::unary)?;
        let depth = self.checked_depth(position, operand.depth)?;
        Ok(Node {
            expr: Expr::unary(op, operand.expr),
            depth,
        })
    }

    fn primary(&mut self) -> Result<Node, SyntaxError> {
        let leaf = |expr| Ok(Node { expr, depth: 1 });
        let literal = match self.peek() {
            TokenKind::Integer(i) => Expr::Literal(Literal::Integer(*i)),
            TokenKind::Real(r) => Expr::Literal(Literal::Real(*r)),
            TokenKind::Str(s) => Expr::Literal(Literal::String(s.clone())),
            TokenKind::Boolean(b) => Expr::Literal(Literal::Boolean(*b)),
            TokenKind::Duration(d) => Expr::Duration(*d),
            TokenKind::LParen => {
                self.advance();
                let inner = self.nested(|p| p.binary(1))?;
                self.expect(&TokenKind::RParen, "')' closing parenthesized expression")?;
                return Ok(inner);
            }
            TokenKind::LBrace => return self.nested(Self::object),
            TokenKind::LBracket => return self.nested(Self::array),
            TokenKind::Identifier(_) => return self.variable_or_call(),
            _ => return Err(self.unexpected("an expression")),
        };
        self.advance();
        leaf(literal)
    }

    fn object(&mut self) -> Result<Node, SyntaxError> {
        let position = self.position();
        self.advance();
        let mut fields = BTreeMap::new();
        let mut depth = 0;
        while *self.peek() != TokenKind::RBrace && !self.at_end() {
            let key = match self.peek() {
                TokenKind::Str(key) | TokenKind::Identifier(key) => key.clone(),
                _ => return Err(self.unexpected("dictionary key (string or identifier)")),
            };
            self.advance();
            self.expect(&TokenKind::Colon, "':' after dictionary key")?;
            let value = self.binary(1)?;
            depth = depth.max(value.depth);
            fields.insert(key, value.expr);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RBrace, "'}' closing dictionary literal")?;
        let depth = self.checked_depth(position, depth)?;
        Ok(Node {
            expr: Expr::Object(fields),
            depth,
        })
    }

    fn array(&mut self) -> Result<Node, SyntaxError> {
        let position = self.position();
        self.advance();
        let (items, depth) = self.list(&TokenKind::RBracket)?;
        self.expect(&TokenKind::RBracket, "']' closing array literal")?;
        let depth = self.checked_depth(position, depth)?;
        Ok(Node {
            expr: Expr::Array(items),
            depth,
        })
    }

    /// `expr, expr, …` up to (not including) `close`.
    fn list(&mut self, close: &TokenKind) -> Result<(Vec<Expr>, usize), SyntaxError> {
        let mut items = Vec::new();
        let mut depth = 0;
        while self.peek() != close && !self.at_end() {
            let item = self.binary(1)?;
            depth = depth.max(item.depth);
            items.push(item.expr);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        Ok((items, depth))
    }

    /// `path`, `path(arguments)` or `path is type`. Members, `["key"]` and `[index]` are joined into Swift's
    /// path text and resolved from it (see [`VarPath`]).
    fn variable_or_call(&mut self) -> Result<Node, SyntaxError> {
        let start = self.position();
        let mut text = self.expect_identifier("identifier")?;
        let mut subscripted = false;
        loop {
            if self.eat(&TokenKind::Dot) {
                let TokenKind::Identifier(member) = self.peek() else {
                    return Err(self.unexpected("member name after '.'"));
                };
                text.push('.');
                text.push_str(member);
                self.advance();
            } else if self.eat(&TokenKind::LBracket) {
                subscripted = true;
                match self.peek() {
                    TokenKind::Str(key) => {
                        text.push('.');
                        text.push_str(key);
                    }
                    TokenKind::Integer(index) => text.push_str(&format!("[{index}]")),
                    _ => return Err(self.unexpected("string key or integer index inside '[ ]'")),
                }
                self.advance();
                self.expect(&TokenKind::RBracket, "']' closing subscript")?;
            } else {
                break;
            }
        }
        if !subscripted && *self.peek() == TokenKind::LParen {
            let position = self.position();
            self.advance();
            let (arguments, depth) = self.nested(|p| p.list(&TokenKind::RParen))?;
            self.expect(&TokenKind::RParen, "')' closing function call")?;
            let depth = self.checked_depth(position, depth)?;
            return Ok(Node {
                expr: Expr::Call {
                    name: text,
                    arguments,
                },
                depth,
            });
        }
        let path = VarPath::from_text(&text)
            .ok_or_else(|| self.error_at(start, SyntaxErrorKind::UnreadablePath(text.clone())))?;
        if !self.eat_keyword(Keyword::Is) {
            return Ok(Node {
                expr: Expr::Variable(path),
                depth: 1,
            });
        }
        let type_name = match self.peek() {
            TokenKind::Keyword(Keyword::String) => TypeName::String,
            TokenKind::Keyword(Keyword::Number) => TypeName::Number,
            TokenKind::Keyword(Keyword::Integer) => TypeName::Integer,
            TokenKind::Keyword(Keyword::Real) => TypeName::Real,
            TokenKind::Keyword(Keyword::Boolean) => TypeName::Boolean,
            TokenKind::Keyword(Keyword::Array) => TypeName::Array,
            TokenKind::Keyword(Keyword::Object) => TypeName::Object,
            TokenKind::Identifier(word) => TypeName::from_word(word),
            _ => return Err(self.unexpected("type name after 'is'")),
        };
        self.advance();
        Ok(Node {
            expr: Expr::TypeCheck { path, type_name },
            depth: 1,
        })
    }
}
