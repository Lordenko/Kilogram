//! JSON Schema (draft 2020-12) з тих самих таблиць, за якими перевіряє `design`: нейронці — у набір,
//! редакторові — для підказок.

use std::fmt::Write as _;

use crate::BUILT_IN;
use crate::words::{
    self, COMMON, COMPONENTS, Children, FONTS, ICONS, Kind, PAINTS, Prop, SCREENS, Screen, TEXTS,
    WEIGHTS, WIDGETS,
};

/// Схема формату. Довільних рядків у таблицях немає: лише латиниця без лапок, це доводить тест.
pub fn schema() -> String {
    let mut colors = String::new();
    for (at, key) in words::slot_keys().enumerate() {
        comma(&mut colors, at);
        let _ = write!(colors, "\"{key}\":{{\"$ref\":\"#/$defs/color\"}}");
    }
    let mut texts = String::new();
    for (at, role) in TEXTS.iter().enumerate() {
        comma(&mut texts, at);
        let _ = write!(
            texts,
            "\"{}\":{{\"description\":\"{}\",\"type\":\"object\",\"additionalProperties\":false,\
             \"properties\":{{\"size\":{{\"type\":\"number\",\"minimum\":{},\"maximum\":28}},\
             \"weight\":{{\"enum\":[{}]}}}}}}",
            role.key,
            role.about,
            role.min,
            list(WEIGHTS.iter().map(|(key, _)| *key)),
        );
    }
    let mut components = String::new();
    for (at, component) in COMPONENTS.iter().enumerate() {
        comma(&mut components, at);
        let _ = write!(
            components,
            "\"{}\":{{\"type\":\"object\",\"additionalProperties\":false,\"properties\":{{{}}}}}",
            component.key,
            props(component.props.iter(), None),
        );
    }
    let (mut screens, mut widgets) = (String::new(), String::new());
    for (at, screen) in SCREENS.iter().enumerate() {
        comma(&mut screens, at);
        comma(&mut widgets, at);
        let _ = write!(
            screens,
            "\"{0}\":{{\"description\":\"{1}\",\"$ref\":\"#/$defs/{0}\"}}",
            screen.key, screen.about,
        );
        let _ = write!(
            widgets,
            "\"{}\":{{\"oneOf\":[{}]}}",
            screen.key,
            nodes(screen)
        );
    }
    format!(
        "{{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\
         \"title\":\"Kilogram design, format 1\",\"type\":\"object\",\
         \"additionalProperties\":false,\"required\":[\"kilogram_design\",\"name\"],\
         \"properties\":{{\"kilogram_design\":{{\"const\":1}},\
         \"name\":{{\"type\":\"string\",\"minLength\":1,\"maxLength\":64}},\
         \"base\":{{\"enum\":[{bases}],\"default\":\"standard\"}},\
         \"tokens\":{{\"type\":\"object\",\"additionalProperties\":false,\"properties\":{{\
         \"light\":{{\"$ref\":\"#/$defs/colors\"}},\"dark\":{{\"$ref\":\"#/$defs/colors\"}},\
         \"font\":{{\"enum\":[{fonts}]}},\
         \"text\":{{\"type\":\"object\",\"additionalProperties\":false,\"properties\":{{{texts}}}}}}}}},\
         \"components\":{{\"type\":\"object\",\"additionalProperties\":false,\
         \"properties\":{{{components}}}}},\
         \"images\":{{\"type\":\"object\",\"maxProperties\":8,\
         \"propertyNames\":{{\"pattern\":\"^[a-z0-9_]{{1,64}}$\"}},\
         \"additionalProperties\":{{\"type\":\"string\"}}}},\
         \"screens\":{{\"type\":\"object\",\"additionalProperties\":false,\
         \"properties\":{{{screens}}}}}}},\
         \"$defs\":{{\"color\":{{\"anyOf\":[{{\"type\":\"string\",\
         \"pattern\":\"^#([0-9a-fA-F]{{6}}|[0-9a-fA-F]{{8}})$\"}},{{\"enum\":[{slots}]}}]}},\
         \"colors\":{{\"type\":\"object\",\"additionalProperties\":false,\
         \"properties\":{{{colors}}}}},{widgets}}}}}",
        bases = list(BUILT_IN.iter().map(|(name, _)| *name)),
        fonts = list(FONTS.iter().map(|(key, _)| *key)),
        slots = list(words::slot_keys()),
    )
}

/// Віджети, можливі на екрані.
fn nodes(screen: &Screen) -> String {
    let mut nodes = String::new();
    let mut node = |key: &str, about: &str, body: String, required: Vec<&str>| {
        let first = nodes.len();
        comma(&mut nodes, first);
        let required = list(["type"].into_iter().chain(required));
        let _ = write!(
            nodes,
            "{{\"description\":\"{about}\",\"type\":\"object\",\"additionalProperties\":false,\
             \"required\":[{required}],\"properties\":{{\"type\":{{\"const\":\"{key}\"}},{body}}}}}",
        );
    };
    for widget in WIDGETS {
        // Чого екран не має, того віджет не покаже.
        let empty = widget.props.iter().any(|prop| {
            prop.needed
                && match prop.kind {
                    Kind::Field => screen.fields.is_empty(),
                    Kind::Action => screen.actions.is_empty(),
                    _ => false,
                }
        });
        if empty {
            continue;
        }
        let mut body = props(widget.props.iter().chain(COMMON), Some(screen));
        let mut required: Vec<_> = widget
            .props
            .iter()
            .filter(|prop| prop.needed)
            .map(|prop| prop.key)
            .collect();
        let inside = format!("{{\"$ref\":\"#/$defs/{}\"}}", screen.key);
        match widget.children {
            Children::None => {}
            Children::One => {
                let _ = write!(body, ",\"child\":{inside}");
                required.push("child");
            }
            Children::Many => {
                let _ = write!(
                    body,
                    ",\"children\":{{\"type\":\"array\",\"items\":{inside}}}"
                );
                required.push("children");
            }
        }
        node(widget.key, widget.about, body, required);
    }
    for part in screen.parts {
        node(
            part.key,
            part.about,
            props(COMMON.iter(), Some(screen)),
            Vec::new(),
        );
    }
    nodes
}

fn props<'a>(all: impl Iterator<Item = &'a Prop>, screen: Option<&Screen>) -> String {
    let mut text = String::new();
    for prop in all {
        let named = |keys: Vec<&str>| format!("\"enum\":[{}]", list(keys.into_iter()));
        let body = match prop.kind {
            Kind::Number(min, max) => {
                format!("\"type\":\"number\",\"minimum\":{min},\"maximum\":{max}")
            }
            Kind::Flag => "\"type\":\"boolean\"".to_owned(),
            Kind::Choice(names) => named(names.to_vec()),
            Kind::Paint => named(PAINTS.iter().map(|paint| paint.key).collect()),
            Kind::Text => named(TEXTS.iter().map(|role| role.key).collect()),
            Kind::Icon => named(ICONS.iter().map(|icon| icon.key).collect()),
            Kind::Image => "\"type\":\"string\"".to_owned(),
            Kind::Field => named(screen.map_or(Vec::new(), |screen| {
                screen.fields.iter().map(|field| field.key).collect()
            })),
            Kind::Condition => {
                let flags = screen.map_or(&[][..], |screen| screen.flags);
                // Порожній `enum` схема забороняє: без умов немає й властивості.
                if flags.is_empty() {
                    continue;
                }
                named(flags.iter().map(|(key, _)| *key).collect())
            }
            Kind::Action => named(screen.map_or(Vec::new(), |screen| {
                screen.actions.iter().map(|(key, _)| *key).collect()
            })),
        };
        let first = text.len();
        comma(&mut text, first);
        let _ = write!(
            text,
            "\"{}\":{{\"description\":\"{}\",{body}}}",
            prop.key, prop.about
        );
    }
    text
}

fn comma(text: &mut String, before: usize) {
    if before > 0 {
        text.push(',');
    }
}

fn list(keys: impl Iterator<Item = impl std::fmt::Display>) -> String {
    let mut text = String::new();
    for (at, key) in keys.enumerate() {
        comma(&mut text, at);
        let _ = write!(text, "\"{key}\"");
    }
    text
}
