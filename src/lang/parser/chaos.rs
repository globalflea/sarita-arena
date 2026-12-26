// Copyright (c) 2026 the Sarita project authors

//! Faults after `chaos`.

use super::Parser;
use crate::lang::ast::{ChaosFault, DeviceTarget, Direction, MessageFault, MessageFaultKind};
use crate::lang::error::{SyntaxError, SyntaxErrorKind};
use crate::lang::token::{Keyword, TokenKind};

impl Parser<'_> {
    /// After `chaos`: one fault.
    pub(super) fn chaos_fault(&mut self) -> Result<ChaosFault, SyntaxError> {
        if let Some(fault) = self.message_or_device_fault()? {
            return Ok(fault);
        }
        if self.eat_keyword(Keyword::Partition) {
            let group_a = self.name_list("partition group")?;
            self.expect_keyword(Keyword::From, "'from' between partition groups")?;
            let group_b = self.name_list("partition group")?;
            self.expect_keyword(Keyword::For, "'for' before partition duration")?;
            let duration = self.expect_duration("partition duration")?;
            Ok(ChaosFault::Partition {
                group_a,
                group_b,
                duration,
            })
        } else if self.eat_keyword(Keyword::Drop) {
            self.expect_keyword(Keyword::On, "'on' after 'drop'")?;
            let target = self.expect_identifier("drop target")?;
            self.expect_keyword(Keyword::Rate, "'rate' after target")?;
            let rate = self.rate_value("drop", "drop rate between 0 and 1")?;
            self.expect_keyword(Keyword::For, "'for' after rate")?;
            let duration = self.expect_duration("drop duration")?;
            Ok(ChaosFault::Drop {
                target,
                rate,
                duration,
            })
        } else if self.eat_keyword(Keyword::Crash) {
            let target = self.expect_identifier("crash target")?;
            let mut restart_after = None;
            if self.eat_keyword(Keyword::Restart) {
                self.expect_keyword(Keyword::After, "'after' after 'restart'")?;
                restart_after = Some(self.expect_duration("restart delay")?);
            }
            Ok(ChaosFault::Crash {
                target,
                restart_after,
            })
        } else if self.eat_keyword(Keyword::Latency) {
            self.expect_keyword(Keyword::On, "'on' after 'latency'")?;
            let target = self.expect_identifier("latency target")?;
            self.expect_keyword(Keyword::Delay, "'delay' after target")?;
            let delay = self.expect_duration("delay duration")?;
            self.expect_keyword(Keyword::For, "'for' after delay")?;
            let duration = self.expect_duration("latency duration")?;
            Ok(ChaosFault::Latency {
                target,
                delay,
                duration,
            })
        } else if self.eat_keyword(Keyword::Heal) {
            if matches!(self.peek(), TokenKind::Identifier(_)) {
                let position = self.position();
                return Err(self.error_at(
                    position,
                    SyntaxErrorKind::Unsupported(
                        "healing a single node ('heal <node>'); use 'heal all'".into(),
                    ),
                ));
            }
            self.expect_keyword(Keyword::All, "'all' after 'heal'")?;
            Ok(ChaosFault::HealAll)
        } else {
            Err(self.unexpected(
                "chaos kind (partition, drop, duplicate, reorder, status, stall, corrupt, disconnect, fault, crash, stop, start, latency, heal)",
            ))
        }
    }

    /// The message and device faults, or `None` if the next word starts none of them.
    fn message_or_device_fault(&mut self) -> Result<Option<ChaosFault>, SyntaxError> {
        let directional = matches!(
            self.peek_next(),
            TokenKind::Keyword(Keyword::To | Keyword::From)
        );
        if self.at_keyword(Keyword::Drop) && directional {
            self.advance();
            return self
                .message_fault("drop")
                .map(|f| Some(ChaosFault::Message(f)));
        }
        let TokenKind::Identifier(word) = self.peek() else {
            return Ok(None);
        };
        let word = word.clone();
        match word.as_str() {
            "duplicate" | "reorder" | "status" | "stall" | "corrupt" => {
                self.advance();
                self.message_fault(&word)
                    .map(|f| Some(ChaosFault::Message(f)))
            }
            "stop" | "start" if matches!(self.peek_next(), TokenKind::Identifier(_)) => {
                self.advance();
                let target = self.expect_identifier(&format!("{word} target"))?;
                if word == "start" {
                    return Ok(Some(ChaosFault::Start { target }));
                }
                let mut restart_after = None;
                if self.eat_keyword(Keyword::Restart) {
                    self.expect_keyword(Keyword::After, "'after' after 'restart'")?;
                    restart_after = Some(self.expect_duration("restart delay")?);
                }
                Ok(Some(ChaosFault::Stop {
                    target,
                    restart_after,
                }))
            }
            "disconnect" => {
                self.advance();
                let target = self.endpoint("node to disconnect")?;
                self.expect_keyword(Keyword::For, "'for' after the node")?;
                let duration = self.expect_duration("disconnect duration")?;
                Ok(Some(ChaosFault::Disconnect { target, duration }))
            }
            "fault" => {
                self.advance();
                let target = if self.take_word("tagged") {
                    let key = self.expect_identifier("tag name")?;
                    self.expect(&TokenKind::Colon, &format!("':' after {key}"))?;
                    let value = self.expect_string("tag value")?;
                    DeviceTarget::Tagged { key, value }
                } else {
                    DeviceTarget::Node(self.endpoint("mock")?)
                };
                if !self.take_word("code") {
                    return Err(self.unexpected("'code'"));
                }
                let code = self.expect_string("fault code")?;
                self.expect_keyword(Keyword::For, "'for' after the code")?;
                let duration = self.expect_duration("fault duration")?;
                Ok(Some(ChaosFault::Device {
                    target,
                    code,
                    duration,
                }))
            }
            _ => Ok(None),
        }
    }

    /// After the fault word: `to|from X <arguments> for d`.
    fn message_fault(&mut self, word: &str) -> Result<MessageFault, SyntaxError> {
        let direction = if self.eat_keyword(Keyword::To) {
            Direction::To
        } else if self.eat_keyword(Keyword::From) {
            Direction::From
        } else {
            return Err(self.unexpected(format!("'to' or 'from' after '{word}'")));
        };
        let target = self.endpoint("node")?;
        let kind = match word {
            "drop" => MessageFaultKind::Drop {
                rate: self.rate(word)?,
            },
            "duplicate" => MessageFaultKind::Duplicate {
                rate: self.rate(word)?,
            },
            "corrupt" => MessageFaultKind::Corrupt {
                rate: self.rate(word)?,
            },
            "reorder" => {
                if !self.take_word("window") {
                    return Err(self.unexpected("'window'"));
                }
                MessageFaultKind::Reorder {
                    window: self.expect_duration("reorder window")?,
                }
            }
            "stall" => {
                self.expect_keyword(Keyword::Delay, "'delay' after the node")?;
                MessageFaultKind::Stall {
                    delay: self.expect_duration("stall delay")?,
                }
            }
            _ => {
                if !self.take_word("code") {
                    return Err(self.unexpected("'code'"));
                }
                let position = self.position();
                let code = match *self.peek() {
                    TokenKind::Integer(code) => {
                        u16::try_from(code).ok().filter(|c| (100..=599).contains(c))
                    }
                    _ => None,
                };
                let Some(code) = code else {
                    return Err(self.invalid_property(
                        position,
                        "code",
                        "chaos status (an HTTP status, 100...599)",
                    ));
                };
                self.advance();
                let rate = if self.at_keyword(Keyword::Rate) {
                    self.rate(word)?
                } else {
                    1.0
                };
                MessageFaultKind::Status { code, rate }
            }
        };
        self.expect_keyword(Keyword::For, "'for' before the duration")?;
        let duration = self.expect_duration(&format!("{word} duration"))?;
        Ok(MessageFault {
            kind,
            direction,
            target,
            duration,
        })
    }

    /// `rate r`, 0 to 1.
    fn rate(&mut self, context: &str) -> Result<f64, SyntaxError> {
        self.expect_keyword(Keyword::Rate, &format!("'rate' in chaos {context}"))?;
        self.rate_value(context, "rate between 0 and 1")
    }

    /// A number from 0 to 1 at the next token.
    fn rate_value(&mut self, context: &str, expected: &str) -> Result<f64, SyntaxError> {
        let position = self.position();
        let value = match *self.peek() {
            TokenKind::Real(r) => r,
            TokenKind::Integer(i) => i as f64,
            _ => return Err(self.unexpected(expected)),
        };
        self.advance();
        if !(0.0..=1.0).contains(&value) {
            return Err(self.invalid_property(
                position,
                "rate",
                format!("chaos {context} (must be between 0 and 1)"),
            ));
        }
        Ok(value)
    }
}
