use std::fmt;

use serde::Serialize;

/// A problem found while reading a program, placed precisely enough for an
/// editor to underline exactly the offending text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    /// 1 based.
    pub line: u32,
    /// 1 based, in characters.
    pub column: u32,
    /// Characters to underline, at least 1.
    pub length: u32,
    pub message: String,
    /// What to try instead, when there is an obvious answer.
    pub hint: Option<String>,
}

impl Diagnostic {
    pub fn new(line: u32, column: u32, length: u32, message: impl Into<String>) -> Self {
        Self {
            line,
            column,
            length: length.max(1),
            message: message.into(),
            hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "line {}, column {}: {}", self.line, self.column, self.message)?;

        if let Some(hint) = &self.hint {
            write!(f, " ({})", hint)?;
        }

        Ok(())
    }
}
