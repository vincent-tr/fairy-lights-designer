mod diagnostic;
mod lexer;
mod parser;

pub use diagnostic::Diagnostic;

use crate::compiler::ast::Program;

use lexer::lex;
use parser::Parser;

/// Reads a program written in the textual language.
///
/// Variables come out in the order they first appear, which is the parser's
/// own choice: nothing in the text records the order the block editor used.
pub fn parse(source: &str) -> Result<Program, Diagnostic> {
    let tokens = lex(source)?;

    Parser::new(&tokens).program()
}
