use super::Diagnostic;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    Name(String),
    Number(i32),

    Def,
    Return,
    If,
    Elif,
    Else,
    While,
    Until,
    Repeat,
    For,
    In,
    Break,
    Continue,
    And,
    Or,
    Not,
    True,
    False,

    Plus,
    Minus,
    Star,
    StarStar,
    Slash,
    Percent,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Assign,
    LeftParen,
    RightParen,
    Comma,
    Colon,

    Newline,
    Indent,
    Dedent,
    Eof,
}

impl TokenKind {
    /// How the token is written, for messages like "expected ':'".
    pub fn describe(&self) -> String {
        match self {
            TokenKind::Name(name) => format!("'{}'", name),
            TokenKind::Number(value) => format!("'{}'", value),
            TokenKind::Def => "'def'".into(),
            TokenKind::Return => "'return'".into(),
            TokenKind::If => "'if'".into(),
            TokenKind::Elif => "'elif'".into(),
            TokenKind::Else => "'else'".into(),
            TokenKind::While => "'while'".into(),
            TokenKind::Until => "'until'".into(),
            TokenKind::Repeat => "'repeat'".into(),
            TokenKind::For => "'for'".into(),
            TokenKind::In => "'in'".into(),
            TokenKind::Break => "'break'".into(),
            TokenKind::Continue => "'continue'".into(),
            TokenKind::And => "'and'".into(),
            TokenKind::Or => "'or'".into(),
            TokenKind::Not => "'not'".into(),
            TokenKind::True => "'True'".into(),
            TokenKind::False => "'False'".into(),
            TokenKind::Plus => "'+'".into(),
            TokenKind::Minus => "'-'".into(),
            TokenKind::Star => "'*'".into(),
            TokenKind::StarStar => "'**'".into(),
            TokenKind::Slash => "'/'".into(),
            TokenKind::Percent => "'%'".into(),
            TokenKind::Equal => "'=='".into(),
            TokenKind::NotEqual => "'!='".into(),
            TokenKind::Less => "'<'".into(),
            TokenKind::LessEqual => "'<='".into(),
            TokenKind::Greater => "'>'".into(),
            TokenKind::GreaterEqual => "'>='".into(),
            TokenKind::Assign => "'='".into(),
            TokenKind::LeftParen => "'('".into(),
            TokenKind::RightParen => "')'".into(),
            TokenKind::Comma => "','".into(),
            TokenKind::Colon => "':'".into(),
            TokenKind::Newline => "the end of the line".into(),
            TokenKind::Indent => "an indented block".into(),
            TokenKind::Dedent => "the end of the block".into(),
            TokenKind::Eof => "the end of the program".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub line: u32,
    pub column: u32,
    pub length: u32,
}

impl Token {
    pub fn diagnostic(&self, message: impl Into<String>) -> Diagnostic {
        Diagnostic::new(self.line, self.column, self.length, message)
    }
}

const INDENT_WIDTH: usize = 4;

/// Turns the source into tokens, with INDENT and DEDENT standing in for the
/// block structure that the layout implies.
pub fn lex(source: &str) -> Result<Vec<Token>, Diagnostic> {
    let mut tokens = Vec::new();
    let mut levels: Vec<usize> = vec![0];
    let mut line_number: u32 = 0;

    for raw_line in source.split('\n') {
        line_number += 1;

        let line: Vec<char> = raw_line.chars().collect();
        let indent = measure_indent(&line, line_number)?;

        // Blank and comment only lines carry no structure at all.
        if indent.is_none() {
            continue;
        }
        let indent = indent.unwrap();

        emit_indentation(&mut tokens, &mut levels, indent, line_number)?;
        lex_line(&mut tokens, &line, indent, line_number)?;

        tokens.push(Token {
            kind: TokenKind::Newline,
            line: line_number,
            column: (line.len() + 1) as u32,
            length: 1,
        });
    }

    let end_line = line_number.max(1);
    while levels.len() > 1 {
        levels.pop();
        tokens.push(Token {
            kind: TokenKind::Dedent,
            line: end_line,
            column: 1,
            length: 1,
        });
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        line: end_line,
        column: 1,
        length: 1,
    });

    Ok(tokens)
}

/// The line's indentation, or None when the line holds nothing but spaces and
/// perhaps a comment.
fn measure_indent(line: &[char], line_number: u32) -> Result<Option<usize>, Diagnostic> {
    let mut indent = 0;

    for (offset, character) in line.iter().enumerate() {
        match character {
            ' ' => indent += 1,
            '\t' => {
                return Err(Diagnostic::new(
                    line_number,
                    (offset + 1) as u32,
                    1,
                    "this line is indented with a tab",
                )
                .with_hint(format!("use {} spaces instead", INDENT_WIDTH)))
            }
            '\r' | '#' => return Ok(None),
            _ => return Ok(Some(indent)),
        }
    }

    Ok(None)
}

fn emit_indentation(
    tokens: &mut Vec<Token>,
    levels: &mut Vec<usize>,
    indent: usize,
    line_number: u32,
) -> Result<(), Diagnostic> {
    let current = *levels.last().expect("the outermost level is never popped");

    if indent > current {
        levels.push(indent);
        tokens.push(Token {
            kind: TokenKind::Indent,
            line: line_number,
            column: 1,
            length: (indent + 1) as u32,
        });

        return Ok(());
    }

    while indent < *levels.last().expect("the outermost level is never popped") {
        levels.pop();
        tokens.push(Token {
            kind: TokenKind::Dedent,
            line: line_number,
            column: 1,
            length: 1,
        });
    }

    if indent != *levels.last().expect("the outermost level is never popped") {
        return Err(Diagnostic::new(
            line_number,
            1,
            (indent + 1) as u32,
            "this line does not line up with any block above it",
        )
        .with_hint("line it up with one of the lines above"));
    }

    Ok(())
}

fn lex_line(
    tokens: &mut Vec<Token>,
    line: &[char],
    start: usize,
    line_number: u32,
) -> Result<(), Diagnostic> {
    let mut index = start;

    while index < line.len() {
        let character = line[index];

        if character == ' ' || character == '\r' {
            index += 1;
            continue;
        }

        if character == '#' {
            break;
        }

        let column = (index + 1) as u32;

        if character.is_ascii_digit() {
            let begin = index;
            while index < line.len() && line[index].is_ascii_digit() {
                index += 1;
            }

            let text: String = line[begin..index].iter().collect();
            let value = text.parse::<i32>().map_err(|_| {
                Diagnostic::new(
                    line_number,
                    column,
                    (index - begin) as u32,
                    format!("{} is too big a number", text),
                )
            })?;

            tokens.push(Token {
                kind: TokenKind::Number(value),
                line: line_number,
                column,
                length: (index - begin) as u32,
            });

            continue;
        }

        if character.is_ascii_alphabetic() || character == '_' {
            let begin = index;
            while index < line.len() && (line[index].is_ascii_alphanumeric() || line[index] == '_')
            {
                index += 1;
            }

            let text: String = line[begin..index].iter().collect();

            tokens.push(Token {
                kind: keyword(&text).unwrap_or(TokenKind::Name(text)),
                line: line_number,
                column,
                length: (index - begin) as u32,
            });

            continue;
        }

        let rest = &line[index..];
        let (kind, width) = symbol(rest).ok_or_else(|| {
            Diagnostic::new(
                line_number,
                column,
                1,
                format!("'{}' does not mean anything here", character),
            )
        })?;

        tokens.push(Token {
            kind,
            line: line_number,
            column,
            length: width as u32,
        });

        index += width;
    }

    Ok(())
}

fn keyword(text: &str) -> Option<TokenKind> {
    Some(match text {
        "def" => TokenKind::Def,
        "return" => TokenKind::Return,
        "if" => TokenKind::If,
        "elif" => TokenKind::Elif,
        "else" => TokenKind::Else,
        "while" => TokenKind::While,
        "until" => TokenKind::Until,
        "repeat" => TokenKind::Repeat,
        "for" => TokenKind::For,
        "in" => TokenKind::In,
        "break" => TokenKind::Break,
        "continue" => TokenKind::Continue,
        "and" => TokenKind::And,
        "or" => TokenKind::Or,
        "not" => TokenKind::Not,
        "True" => TokenKind::True,
        "False" => TokenKind::False,
        _ => return None,
    })
}

fn symbol(rest: &[char]) -> Option<(TokenKind, usize)> {
    let two: String = rest.iter().take(2).collect();

    let kind = match two.as_str() {
        "**" => return Some((TokenKind::StarStar, 2)),
        "==" => return Some((TokenKind::Equal, 2)),
        "!=" => return Some((TokenKind::NotEqual, 2)),
        "<=" => return Some((TokenKind::LessEqual, 2)),
        ">=" => return Some((TokenKind::GreaterEqual, 2)),
        _ => match rest[0] {
            '+' => TokenKind::Plus,
            '-' => TokenKind::Minus,
            '*' => TokenKind::Star,
            '/' => TokenKind::Slash,
            '%' => TokenKind::Percent,
            '<' => TokenKind::Less,
            '>' => TokenKind::Greater,
            '=' => TokenKind::Assign,
            '(' => TokenKind::LeftParen,
            ')' => TokenKind::RightParen,
            ',' => TokenKind::Comma,
            ':' => TokenKind::Colon,
            _ => return None,
        },
    };

    Some((kind, 1))
}
