// Copyright (c) 2026 the Sarita project authors

//! A file's declarations: `import`, `protocol`, `struct`, `message`, `chain`, `encoding`.

use super::cursor::{Parsed, Parser, Stop};
use crate::lexer::TokenKind;
use crate::syntax::{
    Body, Codes, Declaration, File, Import, Member, Name, Part, ProtocolBlock, Setting,
};

impl Parser<'_> {
    pub(super) fn file(&mut self) -> File {
        let mut file = File::default();
        while !self.at_end() {
            if self.declaration(&mut file).is_err() {
                // A `}` left over from the mistake is passed over; then on to the next declaration.
                while !self.at_end() && !self.at_declaration() {
                    self.bump();
                }
            }
        }
        file
    }

    fn declaration(&mut self, file: &mut File) -> Parsed<()> {
        let documentation = self.documentation();
        if self.eat_word("import") {
            return self.import(file);
        }
        if self.eat_word("protocol") {
            let place = self.place();
            let name = self.text("the protocol's name in quotes")?;
            self.need("{")?;
            let mut settings = Vec::new();
            let whole = self.settings(&mut settings);
            file.protocols.push(ProtocolBlock {
                name,
                place,
                documentation,
                settings,
                broken: !whole,
            });
            return Ok(());
        }
        let message = self.at_word("message");
        let (name, body, whole) = if message || self.at_word("struct") {
            self.bump();
            let name = self.opening("a type's name")?;
            let mut members = Vec::new();
            let whole = self.list("}", |p| p.member(&mut members));
            (name, Body::Struct { message, members }, whole)
        } else if self.eat_word("chain") {
            let name = self.opening("the chain's name")?;
            let mut parts = Vec::new();
            let whole = self.list("}", |p| p.part(&mut parts));
            (name, Body::Chain(parts), whole)
        } else if self.eat_word("encoding") {
            let name = self.opening("the encoding's name")?;
            let mut codes = Vec::new();
            let whole = self.list("}", |p| p.codes(&mut codes));
            (name, Body::Encoding(codes), whole)
        } else {
            return Err(
                self.unexpected("`import`, `protocol`, `struct`, `message`, `chain` or `encoding`")
            );
        };
        file.declarations.push(Declaration {
            name,
            documentation,
            body,
            broken: !whole,
        });
        Ok(())
    }

    /// A declaration's name and its `{`.
    fn opening(&mut self, what: &str) -> Parsed<Name> {
        let name = self.proper_name(what)?;
        self.need("{")?;
        Ok(name)
    }

    fn import(&mut self, file: &mut File) -> Parsed<()> {
        let place = self.place();
        let path = self.text("a file name in quotes")?;
        file.imports.push(Import { path, place });
        self.need(";")
    }

    /// The settings of a `protocol` block, each ended by `;`, and its `}`. Returns whether all of it was read.
    fn settings(&mut self, settings: &mut Vec<Setting>) -> bool {
        let mut whole = true;
        loop {
            if self.eat("}") {
                return whole;
            }
            if self.at_end() || self.at_declaration() {
                self.unexpected("`}`");
                return false;
            }
            match self.setting() {
                Ok(setting) => settings.push(setting),
                Err(Stop) => {
                    whole = false;
                    self.skip_to(&[";"]);
                    self.eat(";");
                }
            }
        }
    }

    fn setting(&mut self) -> Parsed<Setting> {
        let mut key = self.name("a setting")?;
        let mut list = false;
        let value = if key.is("pair") {
            if !self.eat_word("by") {
                return Err(self.unexpected("`by` and a field's name"));
            }
            "pair by".clone_into(&mut key.text);
            self.name("a field's name")?
        } else {
            self.need(":")?;
            list = self.eat("[");
            let value = self.name("a value")?;
            if list {
                self.need("]")?;
            }
            value
        };
        self.need(";")?;
        Ok(Setting { key, value, list })
    }

    fn member(&mut self, members: &mut Vec<Member>) -> Parsed<bool> {
        // `presence(…) { … }` is a block; a field called `presence` is followed by `:`.
        if self.at_word("presence") && self.symbol_ahead(1, "(") {
            members.push(Member::Presence(self.presence()?));
            return Ok(false);
        }
        members.push(Member::Field(self.field()?));
        Ok(true)
    }

    fn part(&mut self, parts: &mut Vec<Part>) -> Parsed<bool> {
        let place = self.place();
        if !self.eat_word("part") {
            return Err(self.unexpected("`part { … }`"));
        }
        self.need("{")?;
        let mut fields = Vec::new();
        let whole = self.list("}", |p| {
            fields.push(p.field()?);
            Ok(true)
        });
        parts.push(Part { place, fields });
        if whole { Ok(false) } else { Err(Stop) }
    }

    fn codes(&mut self, codes: &mut Vec<Codes>) -> Parsed<bool> {
        let (from, to) = self.range()?;
        self.need("=>")?;
        let characters_place = self.place();
        let first = self.character()?;
        let last = if self.eat("..=") {
            self.character()?
        } else {
            first
        };
        codes.push(Codes {
            from,
            to,
            characters: (first, last),
            characters_place,
        });
        Ok(true)
    }

    fn character(&mut self) -> Parsed<char> {
        let TokenKind::Character(c) = self.token(0).kind else {
            return Err(self.unexpected("a character in single quotes"));
        };
        self.bump();
        Ok(c)
    }
}
