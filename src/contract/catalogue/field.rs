// Copyright (c) 2026 the Sarita project authors

//! A field of a message, the same for every source.

use serde_json::{Map, Value as Json, json};

/// Where a field is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Place {
    /// In the path, for `{name}`.
    Path,
    /// In the query.
    Query,
    /// A header.
    Header,
    /// A cookie (always `raw`).
    Cookie,
    /// In the body.
    #[default]
    Body,
}

impl Place {
    /// `path`, `query`, `header`, `cookie` or `body`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Place::Path => "path",
            Place::Query => "query",
            Place::Header => "header",
            Place::Cookie => "cookie",
            Place::Body => "body",
        }
    }
}

/// A field, with the fields inside it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Field {
    /// The name; `None` for the body itself and for the item of an array.
    pub name: Option<String>,
    /// Where it is sent.
    pub place: Place,
    /// Where it is inside its parameter or body: `lines[].count`; empty for the parameter or body itself.
    pub path: String,
    /// `string`, `integer`, `number`, `boolean`, `object`, `array`; `choice` for one of several forms; `any` when the
    /// source does not say (then it is `raw`).
    pub kind: String,
    /// Whether it must be given.
    pub required: bool,
    /// Everything else that is known of the field, by its name in the JSON form: `description`, `format`, `enum`,
    /// `default`, `example`, `minimum`, `pattern`, `unit`, `derived`, …
    pub details: Map<String, Json>,
    /// Why a form cannot show it: it is to be edited as raw JSON.
    pub raw: Option<String>,
    /// Whether it is cut because it holds itself (then it is `raw` too).
    pub recursive: bool,
    /// The fields of an object, in the source's order.
    pub fields: Vec<Field>,
    /// The item of an array.
    pub item: Option<Box<Field>>,
    /// The forms it may have, and what decides.
    pub choice: Option<Choice>,
}

/// One of several forms, by the value of other fields.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Choice {
    /// The deciding fields, by name, in the same object.
    pub on: Vec<String>,
    /// The form that this entry has, when its message names it: the field is of that form.
    pub chosen: Option<String>,
    /// The names of the other forms (with `chosen`).
    pub others: Vec<String>,
    /// Every form (without `chosen`).
    pub alternatives: Vec<Alternative>,
}

/// One form of a choice.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Alternative {
    /// The name of its type.
    pub name: String,
    /// Values of the deciding fields that select it, by name; `None` when none are known.
    pub set: Option<Map<String, Json>>,
    /// The field in this form.
    pub field: Field,
}

impl Field {
    /// The detail called `key`.
    pub fn detail(&self, key: &str) -> Option<&Json> {
        self.details.get(key)
    }

    /// Adds a detail.
    pub(super) fn put(&mut self, key: &str, value: impl Into<Json>) {
        self.details.insert(key.to_owned(), value.into());
    }

    /// Marks it as one to be edited as raw JSON; the first reason stays.
    pub(super) fn mark_raw(&mut self, why: impl Into<String>) {
        self.raw.get_or_insert_with(|| why.into());
        self.fields.clear();
        self.item = None;
        self.choice = None;
    }

    /// The JSON form.
    pub fn to_json(&self) -> Json {
        let mut out = self.details.clone();
        let mut put = |key: &str, value| out.insert(key.to_owned(), value);
        if let Some(name) = &self.name {
            put("name", json!(name));
        }
        put("in", json!(self.place.as_str()));
        put("path", json!(self.path));
        put("type", json!(self.kind));
        put("required", json!(self.required));
        if let Some(reason) = &self.raw {
            put("raw", json!(true));
            put("reason", json!(reason));
        } else if self.kind == "object" {
            put("fields", self.fields.iter().map(Field::to_json).collect());
        }
        if self.recursive {
            put("recursive", json!(true));
        }
        if let Some(item) = &self.item {
            put("item", item.to_json());
        }
        if let Some(choice) = &self.choice {
            put("choice", choice.to_json());
        }
        Json::Object(out)
    }
}

impl Choice {
    fn to_json(&self) -> Json {
        if let Some(chosen) = &self.chosen {
            return json!({ "on": self.on, "chosen": chosen, "others": self.others });
        }
        let alternatives = self.alternatives.iter().map(|alternative| {
            json!({ "name": alternative.name, "set": alternative.set, "field": alternative.field.to_json() })
        });
        json!({ "on": self.on, "alternatives": alternatives.collect::<Vec<_>>() })
    }
}

/// `path` one name further in; a name that would not read as one is quoted.
pub(super) fn inside(path: &str, name: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '$' | '@');
    if name.is_empty() || !name.chars().all(plain) {
        return format!("{path}[{}]", json!(name));
    }
    let dot = if path.is_empty() { "" } else { "." };
    format!("{path}{dot}{name}")
}
