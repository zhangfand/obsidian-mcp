//! The `filter` of find_notes: a CEL expression (Common Expression
//! Language, https://cel.dev) tested against each note.
//!
//! The expression sees two variables. `note` is a map of the note's
//! properties, by name as written in its properties block. `file` is a map
//! with `name` (with `.md`), `basename`, `path`, `folder` (`""` at the root)
//! and `tags` (without `#`).
//!
//! A text property written as a date (`YYYY-MM-DD`, with or without a time)
//! reaches the expression as a timestamp, so it compares by time and not by
//! text. `date("...")` reads the same forms, for the other side of the
//! comparison.

use std::collections::HashMap;
use std::sync::Arc;

use cel::extractors::This;
use cel::{Context, ExecutionError, FunctionContext, Program, Value};
use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime};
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
        let mut root = Context::default();
        root.add_function("date", date_function);
        Ok(Filter { program, root })
    }

    /// Whether the expression gives `true` for the note. An expression that
    /// reads a property the note lacks does not match it, which is how a
    /// filter on a property leaves out the notes without one. Any other
    /// failure is a mistake in the expression, so it comes back as `Err`
    /// with a message for the agent, and the note does not match either.
    pub fn matches(&self, note: &Note) -> Result<bool, String> {
        let mut cx = self.root.new_inner_scope();
        cx.add_variable_from_value("note", properties(note));
        cx.add_variable_from_value("file", file(note));
        match self.program.execute(&cx) {
            Ok(Value::Bool(b)) => Ok(b),
            Ok(other) => Err(format!("the expression gave {other:?}, not true or false")),
            Err(ExecutionError::NoSuchKey(_)) => Ok(false),
            Err(e) => Err(explain(&e, has_date(note))),
        }
    }
}

fn explain(e: &ExecutionError, has_date: bool) -> String {
    let (msg, _) = crate::views::clip(&e.to_string(), ERROR_LIMIT);
    let comparison = matches!(
        e,
        ExecutionError::NoSuchOverload | ExecutionError::ValuesNotComparable(..)
    );
    if comparison && has_date {
        format!(
            "{msg}. This note has a date property, which is a timestamp, not text: compare it with date(\"2026-12-01\") or date(\"2026-12-01 09:30\")."
        )
    } else {
        msg.to_string()
    }
}

/// `YYYY-MM-DD`, or that with ` HH:MM` or `THH:MM`, seconds optional. A
/// time with no zone is taken as written: two such times compare correctly,
/// and a date alone is midnight of that day.
fn parse_date(text: &str) -> Option<DateTime<FixedOffset>> {
    let t = text.trim();
    let naive = if t.len() == 10 {
        NaiveDate::parse_from_str(t, "%Y-%m-%d")
            .ok()?
            .and_hms_opt(0, 0, 0)?
    } else {
        [
            "%Y-%m-%d %H:%M",
            "%Y-%m-%dT%H:%M",
            "%Y-%m-%d %H:%M:%S",
            "%Y-%m-%dT%H:%M:%S",
        ]
        .iter()
        .find_map(|f| NaiveDateTime::parse_from_str(t, f).ok())?
    };
    Some(naive.and_utc().fixed_offset())
}

fn date_function(ftx: &FunctionContext, This(v): This<Value>) -> Result<Value, ExecutionError> {
    match v {
        Value::Timestamp(t) => Ok(Value::Timestamp(t)),
        Value::String(s) => parse_date(&s).map(Value::Timestamp).ok_or_else(|| {
            ftx.error(format!(
                "{:?} is not a date. Write YYYY-MM-DD or YYYY-MM-DD HH:MM.",
                Arc::as_ref(&s)
            ))
        }),
        other => Err(ftx.error(format!("date() takes text, not {other:?}"))),
    }
}

fn has_date(note: &Note) -> bool {
    note.properties
        .entries
        .iter()
        .any(|p| matches!(&p.value, PropertyValue::Text(s) if parse_date(s).is_some()))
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
        PropertyValue::Text(s) => match parse_date(s) {
            Some(t) => Value::Timestamp(t),
            None => s.as_str().into(),
        },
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
