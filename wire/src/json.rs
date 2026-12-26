// Copyright (c) 2026 the Sarita project authors

//! The model as JSON. Keys that do
//! not apply are left out.

use serde_json::{Map, Value, json};

use crate::model::{
    Arm, BitOrder, Body, Constant, Derived, Encoding, Endian, Exchange, Field, Member, Pattern,
    Place, Protocol, Region, TextEncoding, Transport, Type, TypeDeclaration,
};
use crate::ratio::Ratio;

impl Protocol {
    /// The whole model as JSON.
    pub fn to_json(&self) -> Value {
        let mut object = Object::default();
        object.put("name", json!(self.name));
        object.put_some("documentation", self.documentation.as_ref());
        object.put("at", place(self.at));
        object.put("endian", json!(endian(self.endian)));
        let bits = match self.bits {
            BitOrder::MsbFirst => "msb_first",
            BitOrder::LsbFirst => "lsb_first",
        };
        object.put("bits", json!(bits));
        let transport = match self.transport {
            Transport::Tcp => "tcp",
            Transport::Udp => "udp",
        };
        object.put("transport", json!(transport));
        match &self.exchange {
            Exchange::RequestResponse {
                request,
                response,
                pair_by,
            } => {
                object.put("request", json!(request));
                object.put("response", json!(response));
                object.put_some("pairBy", pair_by.as_ref());
            }
            Exchange::Message { message, repeated } => {
                object.put("message", json!(message));
                object.put("repeated", json!(repeated));
            }
        }
        object.put("files", json!(self.files));
        object.put("types", self.types.iter().map(declaration).collect());
        object.put("encodings", self.encodings.iter().map(encoding).collect());
        object.done()
    }
}

#[derive(Default)]
struct Object(Map<String, Value>);

impl Object {
    fn put(&mut self, key: &str, value: Value) {
        self.0.insert(key.to_owned(), value);
    }

    fn put_some<T: Into<Value> + Clone>(&mut self, key: &str, value: Option<&T>) {
        if let Some(value) = value {
            self.put(key, value.clone().into());
        }
    }

    fn done(self) -> Value {
        Value::Object(self.0)
    }
}

fn place(at: Place) -> Value {
    json!({ "file": at.file, "line": at.line, "column": at.column })
}

fn endian(endian: Endian) -> &'static str {
    match endian {
        Endian::Big => "big",
        Endian::Little => "little",
    }
}

/// Every integer of a valid model fits 64 bits; anything else would be written as text rather than lost.
fn integer(value: i128) -> Value {
    if let Ok(value) = i64::try_from(value) {
        json!(value)
    } else if let Ok(value) = u64::try_from(value) {
        json!(value)
    } else {
        json!(value.to_string())
    }
}

fn ratio(value: Ratio) -> Value {
    json!({ "numerator": integer(value.numerator()), "denominator": integer(value.denominator()) })
}

fn declaration(declared: &TypeDeclaration) -> Value {
    let mut object = Object::default();
    object.put("name", json!(declared.name));
    object.put_some("documentation", declared.documentation.as_ref());
    object.put("at", place(declared.at));
    object.put_some("sizeBits", declared.size_bits.as_ref());
    match &declared.body {
        Body::Struct { message, members } => {
            let kind = if *message { "message" } else { "struct" };
            object.put("kind", json!(kind));
            object.put("members", members.iter().map(member).collect());
        }
        Body::Chain { parts } => {
            object.put("kind", json!("chain"));
            let parts = parts.iter().map(|part| {
                let fields: Value = part.fields.iter().map(field).collect();
                json!({ "at": place(part.at), "fields": fields })
            });
            object.put("parts", parts.collect());
        }
    }
    object.done()
}

fn member(member: &Member) -> Value {
    match member {
        Member::Field(one) => json!({ "field": field(one) }),
        Member::Presence(presence) => {
            let slots: Value = presence
                .slots
                .iter()
                .map(|s| json!({ "slot": s.slot, "field": field(&s.field) }))
                .collect();
            json!({ "presence": {
                "at": place(presence.at),
                "bits": presence.bits,
                "extended": presence.extended,
                "slots": slots,
            } })
        }
    }
}

fn field(field: &Field) -> Value {
    let mut object = Object::default();
    object.put("name", json!(field.name));
    object.put_some("documentation", field.documentation.as_ref());
    object.put("at", place(field.at));
    object.put("type", type_of(&field.ty));
    if let Some(constant) = &field.constant {
        let value = match constant {
            Constant::Integer(value) => integer(*value),
            Constant::Flag(value) => json!(value),
            Constant::Number(value) => ratio(*value),
            Constant::Text(value) => json!(value),
            Constant::Bytes(bytes) => {
                json!(bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
            }
        };
        object.put("constant", value);
    }
    if let Some(order) = field.endian {
        object.put("endian", json!(endian(order)));
    }
    if let Some(scale) = field.scale {
        object.put("scale", ratio(scale));
    }
    if let Some(offset) = field.offset {
        object.put("offset", ratio(offset));
    }
    object.put_some("unit", field.unit.as_ref());
    if !field.enumeration.is_empty() {
        let values = field.enumeration.iter().map(|value| {
            let mut object = Object::default();
            object.put("name", json!(value.name));
            object.put("value", integer(value.value));
            object.put_some("documentation", value.documentation.as_ref());
            object.done()
        });
        object.put("enumeration", values.collect());
    }
    if let Some(digits) = field.digits {
        object.put(
            "digits",
            json!({ "base": digits.base, "count": digits.count }),
        );
    }
    if let Some(derived) = &field.derived {
        object.put("derived", derived_from(derived));
    }
    if field.pairs {
        object.put("pairs", json!(true));
    }
    object.done()
}

fn derived_from(derived: &Derived) -> Value {
    match derived {
        Derived::Count { of } => {
            json!({ "kind": "count", "of": { "from": of.name, "to": of.name } })
        }
        Derived::Length { of } => json!({ "kind": "length", "of": region(of) }),
        Derived::Checksum { algorithm, of } => {
            json!({ "kind": "checksum", "algorithm": algorithm.name, "of": region(of) })
        }
    }
}

fn region(region: &Region) -> Value {
    match region {
        Region::Whole => json!("self"),
        Region::Rest => json!("rest"),
        Region::Fields { from, to } => json!({ "from": from.name, "to": to.name }),
    }
}

fn type_of(ty: &Type) -> Value {
    match ty {
        Type::Unsigned(bits) => json!({ "kind": "unsigned", "bits": bits }),
        Type::Signed(bits) => json!({ "kind": "signed", "bits": bits }),
        Type::Bool => json!({ "kind": "bool" }),
        Type::Float(bits) => json!({ "kind": "float", "bits": bits }),
        Type::Bytes(length) => {
            let mut object = Object::default();
            object.put("kind", json!("bytes"));
            object.put_some("length", length.as_ref());
            object.done()
        }
        Type::Text { length, encoding } => {
            let encoding = match encoding {
                TextEncoding::Ascii => "ascii",
                TextEncoding::Utf8 => "utf8",
                TextEncoding::Declared { name, .. } => name,
            };
            json!({ "kind": "text", "length": length, "encoding": encoding })
        }
        Type::Array { element, count } => {
            let mut object = Object::default();
            object.put("kind", json!("array"));
            object.put("element", type_of(element));
            object.put_some("count", count.as_ref());
            object.done()
        }
        Type::Named { name, .. } => json!({ "kind": "named", "name": name }),
        Type::Match { on, arms } => {
            let on: Vec<&str> = on.iter().map(|f| f.name.as_str()).collect();
            json!({ "kind": "match", "on": on, "arms": arms.iter().map(arm).collect::<Value>() })
        }
    }
}

fn arm(arm: &Arm) -> Value {
    let patterns: Value = arm
        .patterns
        .iter()
        .map(|pattern| match pattern {
            Pattern::Any => Value::Null,
            Pattern::Values { from, to } => {
                json!({ "from": integer(*from), "to": integer(*to) })
            }
        })
        .collect();
    json!({ "at": place(arm.at), "patterns": patterns, "type": type_of(&arm.ty) })
}

fn encoding(encoding: &Encoding) -> Value {
    let codes = encoding.codes.iter().map(|range| {
        json!({ "from": range.from, "to": range.to, "firstCharacter": range.first.to_string() })
    });
    let mut object = Object::default();
    object.put("name", json!(encoding.name));
    object.put_some("documentation", encoding.documentation.as_ref());
    object.put("at", place(encoding.at));
    object.put("bits", json!(encoding.bits));
    object.put("codes", codes.collect());
    object.done()
}
