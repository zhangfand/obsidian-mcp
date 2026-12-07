//! The `filter` of find_notes: a CEL expression (Common Expression
//! Language, https://cel.dev) tested against each note.
//!
//! The expression sees two variables. `note` is a map of the note's
//! properties, by name as written in its properties block. `file` is a map
//! with `name` (with `.md`), `basename`, `path`, `folder` (`""` at the root)
//! and `tags` (without `#`).

use std::collections::HashMap;

use cel::{Context, Program, Value};
use vault::{Note, PropertyValue};

use crate::error::ToolError;

/// The most bytes of a CEL error quoted back to the agent.
const ERROR_LIMIT: usize = 600;

pub struct Filter {
    program: Program,
    root: Context<'static>,
}

impl Filter {
    pub fn compile(text: &str) -> Result<Filter, ToolError> {
        let program = Program::compile(text).map_err(|e| {
            let (msg, _) = crate::views::clip(&e.to_string(), ERROR_LIMIT);
            ToolError::invalid(format!("`filter` is not a valid CEL expression: {msg}"))
        })?;
        Ok(Filter {
            program,
            root: Context::default(),
        })
    }

    /// True only when the expression gives `true` for the note. An
    /// expression that fails for a note, such as one that reads a property
    /// the note lacks, does not match it.
    pub fn matches(&self, note: &Note) -> bool {
        let mut cx = self.root.new_inner_scope();
        cx.add_variable_from_value("note", properties(note));
        cx.add_variable_from_value("file", file(note));
        matches!(self.program.execute(&cx), Ok(Value::Bool(true)))
    }
}

fn properties(note: &Note) -> Value {
    let map: HashMap<String, Value> = note
        .properties
        .entries
        .iter()
        .map(|p| (p.name.clone(), value(&p.value)))
        .collect();
    map.into()
}

fn value(v: &PropertyValue) -> Value {
    match v {
        PropertyValue::Empty => Value::Null,
        PropertyValue::Bool(b) => Value::Bool(*b),
        PropertyValue::Integer(i) => Value::Int(*i),
        PropertyValue::Float(f) => Value::Float(*f),
        PropertyValue::Text(s) => s.as_str().into(),
        PropertyValue::List(items) => items.iter().map(value).collect::<Vec<_>>().into(),
        PropertyValue::Object(entries) => entries
            .iter()
            .map(|(k, v)| (k.clone(), value(v)))
            .collect::<HashMap<_, _>>()
            .into(),
    }
}

fn file(note: &Note) -> Value {
    let p = &note.path;
    let tags: Vec<Value> = crate::views::tags(note)
        .into_iter()
        .map(Value::from)
        .collect();
    HashMap::from([
        ("name".to_string(), Value::from(p.file_name())),
        ("basename".to_string(), Value::from(p.stem())),
        ("path".to_string(), Value::from(p.as_str())),
        ("folder".to_string(), Value::from(p.folder())),
        ("tags".to_string(), Value::from(tags)),
    ])
    .into()
}
