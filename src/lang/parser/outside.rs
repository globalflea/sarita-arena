// Copyright (c) 2026 the Sarita project authors

//! The actions that reach outside the run (live runs only): `shell "command" timeout D as name;` and
//! `http METHOD "url" [headers { … }] [payload expr] timeout D as name;`. `shell` and `http` are words, not keywords:
//! they are read only at the start of an action, so they stay usable as names.

use super::Parser;
use crate::lang::ast::{HttpAction, ShellAction};
use crate::lang::error::SyntaxError;
use crate::lang::token::{Keyword, TokenKind};

impl Parser<'_> {
    /// After `shell`: `"command" timeout D as name`.
    pub(super) fn shell_action(&mut self) -> Result<ShellAction, SyntaxError> {
        let command = self.expect_string("command string after 'shell'")?;
        let (timeout, name) = self.limit_and_name("shell")?;
        Ok(ShellAction {
            command,
            timeout,
            name,
        })
    }

    /// After `http`: `METHOD "url" [headers { … }] [payload expr] timeout D as name`.
    pub(super) fn http_action(&mut self) -> Result<HttpAction, SyntaxError> {
        let position = self.position();
        let method = match self.peek() {
            TokenKind::Identifier(word) | TokenKind::Str(word) => word.clone(),
            _ => return Err(self.unexpected("method after 'http' (GET, POST, …)")),
        };
        if method.is_empty()
            || method.len() > 32
            || !method.chars().all(|c| c.is_ascii_alphabetic())
        {
            return Err(self.invalid_property(
                position,
                method,
                "http (a method is 1 to 32 letters)",
            ));
        }
        self.advance();
        let url = self.expect_string("URL string after the method")?;
        let mut headers = None;
        if self.eat_keyword(Keyword::Headers) {
            headers = Some(self.headers()?);
        }
        let mut payload = None;
        if self.eat_keyword(Keyword::Payload) {
            payload = Some(self.expression()?);
        }
        let (timeout, name) = self.limit_and_name("http")?;
        Ok(HttpAction {
            method: method.to_ascii_uppercase(),
            url,
            headers,
            payload,
            timeout,
            name,
        })
    }

    /// `timeout D as name`, both required.
    fn limit_and_name(
        &mut self,
        word: &str,
    ) -> Result<(crate::lang::Duration, String), SyntaxError> {
        self.expect_keyword(Keyword::Timeout, &format!("'timeout' in the {word} action"))?;
        let position = self.position();
        let timeout = self.expect_duration("duration after 'timeout'")?;
        if timeout.as_micros() == 0 {
            return Err(self.invalid_property(
                position,
                "timeout",
                format!("{word} (the time limit must be more than 0)"),
            ));
        }
        if !self.take_word("as") {
            return Err(self.unexpected(format!("'as name' ending the {word} action")));
        }
        let name = self.expect_identifier("name after 'as'")?;
        Ok((timeout, name))
    }
}
