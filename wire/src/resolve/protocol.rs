// Copyright (c) 2026 the Sarita project authors

//! The `protocol` block.

use std::collections::{HashMap, HashSet};

use super::{Frame, Resolved, Resolver};
use crate::error::Place;
use crate::model::{BitOrder, Endian, Exchange, Protocol, Transport};
use crate::syntax::{File, Name, ProtocolBlock, Setting};

const KEYS: [&str; 8] = [
    "endian",
    "bits",
    "transport",
    "request",
    "response",
    "pair by",
    "message",
    "datagram",
];
const SETTINGS: &str =
    "`endian`, `bits`, `transport`, `request`, `response`, `pair by`, `message` or `datagram`";

impl Resolver<'_> {
    /// Reads the block of the first file. The types are filled in by the caller.
    pub(super) fn protocol(&mut self, files: &[File]) -> Resolved {
        for block in files.iter().skip(1).flat_map(|f| &f.protocols) {
            self.issues.add_expecting(
                block.place,
                "an imported file has a `protocol` block",
                "types that protocols share in a file without one",
            );
        }
        let blocks = files.first().map(|f| f.protocols.as_slice());
        let blocks = blocks.unwrap_or_default();
        for block in blocks.iter().skip(1) {
            self.issues.add(block.place, "a second `protocol` block");
        }
        let mut resolved = empty();
        let Some(block) = blocks.first() else {
            let start = Place {
                file: 0,
                line: 1,
                column: 1,
            };
            self.issues.add_expecting(
                start,
                "the description has no `protocol` block",
                "`protocol \"name\" { … }`",
            );
            return resolved;
        };
        resolved.protocol.name.clone_from(&block.name);
        resolved
            .protocol
            .documentation
            .clone_from(&block.documentation);
        resolved.protocol.at = block.place;
        if block.name.trim().is_empty() {
            self.issues.add(block.place, "the protocol has no name");
        }
        let before = self.issues.count();
        self.block(block, &mut resolved);
        resolved.block_whole = !block.broken && self.issues.count() == before;
        resolved
    }

    fn block(&mut self, block: &ProtocolBlock, resolved: &mut Resolved) {
        let mut settings: HashMap<&str, &Setting> = HashMap::new();
        for setting in &block.settings {
            let key = setting.key.text.as_str();
            if setting.key.quoted || !KEYS.contains(&key) {
                self.issues.add_expecting(
                    setting.key.place,
                    format!("unknown setting `{key}`"),
                    SETTINGS,
                );
            } else if settings.insert(key, setting).is_some() {
                self.issues
                    .add(setting.key.place, format!("a second `{key}`"));
            }
            if setting.list && key != "datagram" {
                self.issues.add(
                    setting.value.place,
                    format!("`{key}` takes one value, not a list"),
                );
            }
        }
        let protocol = &mut resolved.protocol;
        let word = |key: &str| settings.get(key).map(|s| &s.value);
        if let Some(endian) = self.one_of(block, "endian", word("endian"), &ENDIANS) {
            protocol.endian = endian;
        }
        if let Some(bits) = self.one_of(block, "bits", word("bits"), &BIT_ORDERS) {
            protocol.bits = bits;
        }
        if let Some(transport) = self.one_of(block, "transport", word("transport"), &TRANSPORTS) {
            protocol.transport = transport;
        }

        let (request, response) = (word("request"), word("response"));
        let (message, datagram) = (word("message"), settings.get("datagram"));
        let missing = |what: &str| format!("the `protocol` block has no `{what}`");
        match (request, response, message) {
            (None, None, None) if !block.broken => self.issues.add_expecting(
                block.place,
                "the `protocol` block does not say what is sent",
                "`request` and `response`, or `message`",
            ),
            (Some(_), None, None) if !block.broken => {
                self.issues.add(block.place, missing("response"));
            }
            (None, Some(_), None) if !block.broken => {
                self.issues.add(block.place, missing("request"));
            }
            (_, _, Some(name)) if request.is_some() || response.is_some() => {
                self.issues.add(
                    name.place,
                    "`message` cannot be combined with `request` and `response`",
                );
            }
            _ => {}
        }
        for name in [request, response, message].into_iter().flatten() {
            if let Some(index) = self.frame(name) {
                resolved.frames.push(Frame {
                    name: name.text.clone(),
                    index,
                    place: name.place,
                });
            }
        }
        if let Some(datagram) = datagram {
            self.datagram(datagram, message, protocol.transport, block.broken);
        }
        if let Some(pair) = word("pair by") {
            if request.is_some() || response.is_some() {
                resolved.pairing = Some((pair.text.clone(), pair.place));
            } else if !block.broken {
                self.issues.add(
                    pair.place,
                    "`pair by` without `request` and `response`: there is nothing to pair",
                );
            }
        }
        let text = |name: Option<&Name>| name.map(|n| n.text.clone()).unwrap_or_default();
        protocol.exchange = if message.is_some() {
            Exchange::Message {
                message: text(message),
                repeated: datagram.is_some(),
            }
        } else {
            Exchange::RequestResponse {
                request: text(request),
                response: text(response),
                pair_by: word("pair by").map(|n| n.text.clone()),
            }
        };
    }

    /// A setting whose value is one of a few words; it must be there.
    fn one_of<T: Copy>(
        &mut self,
        block: &ProtocolBlock,
        key: &str,
        value: Option<&Name>,
        words: &[(&str, T)],
    ) -> Option<T> {
        let expected = || {
            let words: Vec<String> = words.iter().map(|(w, _)| format!("`{w}`")).collect();
            words.join(" or ")
        };
        let Some(value) = value else {
            if !block.broken {
                self.issues.add_expecting(
                    block.place,
                    format!("the `protocol` block has no `{key}`"),
                    format!("`{key}:` {}", expected()),
                );
            }
            return None;
        };
        let found = words.iter().find(|(w, _)| value.is(w)).map(|(_, v)| *v);
        if found.is_none() {
            self.issues.add_expecting(
                value.place,
                format!("unknown value `{}` for `{key}`", value.text),
                expected(),
            );
        }
        found
    }

    /// A type the block names: a declared struct or message.
    fn frame(&mut self, name: &Name) -> Option<usize> {
        let index = self.types.get(name.text.as_str()).copied();
        if index.is_none() {
            self.issues.add_expecting(
                name.place,
                format!("unknown type `{}`", name.text),
                "a declared `message` or `struct`",
            );
        }
        index
    }

    fn datagram(
        &mut self,
        datagram: &Setting,
        message: Option<&Name>,
        transport: Transport,
        broken: bool,
    ) {
        let place = datagram.value.place;
        if transport == Transport::Tcp {
            self.issues.add_expecting(
                datagram.key.place,
                "`datagram` over a byte stream",
                "`transport: udp`",
            );
        }
        let Some(message) = message else {
            if !broken {
                self.issues.add(place, "`datagram` without `message`");
            }
            return;
        };
        if !datagram.list || datagram.value.text != message.text {
            self.issues.add_expecting(
                place,
                "a datagram holds one or more of the protocol's messages",
                format!("`[{}]`", message.text),
            );
        }
    }
}

const ENDIANS: [(&str, Endian); 2] = [("big", Endian::Big), ("little", Endian::Little)];
const BIT_ORDERS: [(&str, BitOrder); 2] = [
    ("msb_first", BitOrder::MsbFirst),
    ("lsb_first", BitOrder::LsbFirst),
];
const TRANSPORTS: [(&str, Transport); 2] = [("tcp", Transport::Tcp), ("udp", Transport::Udp)];

/// What stands where nothing could be read.
fn empty() -> Resolved {
    Resolved {
        protocol: Protocol {
            name: String::new(),
            documentation: None,
            at: Place::default(),
            endian: Endian::Big,
            bits: BitOrder::MsbFirst,
            transport: Transport::Udp,
            exchange: Exchange::Message {
                message: String::new(),
                repeated: false,
            },
            files: Vec::new(),
            types: Vec::new(),
            encodings: Vec::new(),
        },
        unsound: HashSet::new(),
        frames: Vec::new(),
        pairing: None,
        block_whole: false,
    }
}
