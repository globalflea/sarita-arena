// Copyright (c) 2026 the Sarita project authors

//! `allOf`: one schema described from outside, or several objects as one.

use std::collections::BTreeMap;

use super::shape::{Layer, Shape, describes_only};
use crate::contract::ordered::Node;

/// `own` and the parts of `schema`'s `allOf` (and what its `$ref` leads to) as one.
pub(super) fn together(schema: &Node, own: Shape, parts: Vec<Shape>) -> Shape {
    let (describing, mut real): (Vec<Shape>, Vec<Shape>) =
        parts.into_iter().partition(Shape::describes_only);
    let mut outer = own.layers.clone();
    outer.extend(describing.into_iter().flat_map(|part| part.layers));
    let only_describes = own.raw.is_none() && describes_only(schema);
    if real.is_empty() {
        return Shape {
            layers: outer,
            ..own
        };
    }
    if real.len() == 1
        && let Some(mut one) = real.pop_if(|one| only_describes || !(own.object || one.object))
    {
        // One schema, described or narrowed from outside.
        outer.append(&mut one.layers);
        return Shape {
            layers: outer,
            raw: own.raw.or(one.raw),
            ..one
        };
    }
    // Properties beside `allOf` come before those of its parts when they are written before it.
    let at = |key: &str| schema.entries().iter().position(|(name, _)| name == key);
    if !only_describes {
        let first = at("properties").is_some_and(|p| at("allOf").is_none_or(|a| p < a));
        real.insert(if first { 0 } else { real.len() }, own);
    }
    if let Some(bad) = real.iter().find(|part| part.raw.is_some()) {
        return Shape {
            raw: bad.raw.clone(),
            recursive: bad.recursive,
            object: bad.object,
            layers: outer,
            ..Shape::default()
        };
    }
    if !real.iter().all(|part| part.object) {
        return Shape {
            layers: outer,
            ..Shape::raw("a form cannot show 'allOf' of parts that are not all objects")
        };
    }
    merged(outer, real)
}

/// Objects as one: their properties in order of appearance, and everything that one of them requires.
fn merged(layers: Vec<Layer>, parts: Vec<Shape>) -> Shape {
    let mut out = Shape {
        layers,
        object: true,
        ..Shape::default()
    };
    let mut places = BTreeMap::new();
    let mut closed = Vec::new();
    for part in parts {
        if part.closed {
            closed.push(part.properties.len());
        }
        out.required.extend(part.required);
        for property in part.properties {
            let place = places.get(&property.name).copied();
            match place.and_then(|at: usize| out.properties.get_mut(at)) {
                None => {
                    places.insert(property.name.clone(), out.properties.len());
                    out.properties.push(property);
                }
                Some(earlier) => {
                    earlier.twice |= property.twice || !same(&earlier.schema, &property.schema);
                }
            }
        }
    }
    if closed.iter().any(|own| *own < out.properties.len()) {
        out.raw = Some("one part of 'allOf' rules out the properties of another".to_owned());
    }
    out.closed = !closed.is_empty();
    out
}

/// Whether two small schemas say the same.
fn same(one: &Layer, other: &Layer) -> bool {
    const SMALL: usize = 4096;
    let json = |layer: &Layer| layer.node.to_json_within(SMALL);
    json(one).is_some_and(|text| Some(text) == json(other))
}
