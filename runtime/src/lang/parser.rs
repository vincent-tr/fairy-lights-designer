use std::collections::HashSet;

use crate::compiler::ast;

use super::lexer::{Token, TokenKind};
use super::Diagnostic;

/// Names the language owns. A program may call them but never reuse them.
const BUILTINS: [&str; 9] = [
    "set", "sleep", "len", "red", "green", "blue", "rand", "constrain", "range",
];

pub struct Parser<'a> {
    tokens: &'a [Token],
    position: usize,
    variables: Vec<String>,
    declared: HashSet<String>,
}

impl<'a> Parser<'a> {
    pub fn new(tokens: &'a [Token]) -> Self {
        Self {
            tokens,
            position: 0,
            variables: Vec::new(),
            declared: HashSet::new(),
        }
    }

    pub fn program(mut self) -> Result<ast::Program, Diagnostic> {
        let mut items = Vec::new();

        while !self.at(&TokenKind::Eof) {
            items.push(self.statement()?);
        }

        if items.is_empty() {
            return Err(Diagnostic::new(1, 1, 1, "this program is empty")
                .with_hint("try: set(0, 255, 0, 0)"));
        }

        Ok(ast::Program {
            variables: self.variables,
            body: block_node(items),
        })
    }

    // --- statements ---

    fn statement(&mut self) -> Result<ast::Node, Diagnostic> {
        match &self.peek().kind {
            TokenKind::If => self.if_statement(),
            TokenKind::While => self.condition_loop(true),
            TokenKind::Until => self.condition_loop(false),
            TokenKind::Repeat => self.repeat_statement(),
            TokenKind::For => self.for_statement(),
            TokenKind::Break => {
                self.advance();
                self.end_of_line()?;
                Ok(ast::Node::Break(ast::Break {}))
            }
            TokenKind::Continue => {
                self.advance();
                self.end_of_line()?;
                Ok(ast::Node::Continue(ast::Continue {}))
            }
            TokenKind::Name(name) => {
                let name = name.clone();

                match (name.as_str(), &self.peek_at(1).kind) {
                    ("set", TokenKind::LeftParen) => self.set_statement(),
                    ("sleep", TokenKind::LeftParen) => self.sleep_statement(),
                    (_, TokenKind::Assign) => self.assignment(name),
                    _ => self.naked_statement(),
                }
            }
            TokenKind::Indent => Err(self
                .peek()
                .diagnostic("this line is indented but nothing above it opens a block")
                .with_hint("remove the spaces at the start of the line")),
            _ => self.naked_statement(),
        }
    }

    fn if_statement(&mut self) -> Result<ast::Node, Diagnostic> {
        let mut branches = Vec::new();

        self.expect(&TokenKind::If)?;
        branches.push(self.conditional_branch()?);

        while self.accept(&TokenKind::Elif) {
            branches.push(self.conditional_branch()?);
        }

        if self.accept(&TokenKind::Else) {
            self.expect(&TokenKind::Colon)?;
            branches.push(ast::IfBranch {
                condition: None,
                body: Box::new(self.block()?),
            });
        }

        Ok(ast::Node::If(ast::If { branches }))
    }

    fn conditional_branch(&mut self) -> Result<ast::IfBranch, Diagnostic> {
        let condition = self.expression()?;
        self.expect(&TokenKind::Colon)?;

        Ok(ast::IfBranch {
            condition: Some(Box::new(condition)),
            body: Box::new(self.block()?),
        })
    }

    fn condition_loop(&mut self, is_while: bool) -> Result<ast::Node, Diagnostic> {
        self.advance();

        let condition = Box::new(self.expression()?);
        self.expect(&TokenKind::Colon)?;
        let body = Box::new(self.block()?);

        Ok(if is_while {
            ast::Node::While(ast::While { condition, body })
        } else {
            ast::Node::Until(ast::Until { condition, body })
        })
    }

    fn repeat_statement(&mut self) -> Result<ast::Node, Diagnostic> {
        self.expect(&TokenKind::Repeat)?;

        let times = Box::new(self.expression()?);
        self.expect(&TokenKind::Colon)?;
        let body = Box::new(self.block()?);

        Ok(ast::Node::Repeat(ast::Repeat { times, body }))
    }

    fn for_statement(&mut self) -> Result<ast::Node, Diagnostic> {
        self.expect(&TokenKind::For)?;

        let variable = self.variable_name()?;
        self.declare(&variable);

        self.expect(&TokenKind::In)?;
        self.expect_builtin("range")?;

        self.expect(&TokenKind::LeftParen)?;
        let from = Box::new(self.expression()?);
        self.expect(&TokenKind::Comma)?;
        let to = Box::new(self.expression()?);
        self.expect(&TokenKind::Comma)?;
        let by = Box::new(self.expression()?);
        self.expect(&TokenKind::RightParen)?;

        self.expect(&TokenKind::Colon)?;
        let body = Box::new(self.block()?);

        Ok(ast::Node::For(ast::For {
            variable,
            from,
            to,
            by,
            body,
        }))
    }

    fn set_statement(&mut self) -> Result<ast::Node, Diagnostic> {
        self.advance();
        self.expect(&TokenKind::LeftParen)?;

        let index = Box::new(self.expression()?);
        self.expect(&TokenKind::Comma)?;
        let red = Box::new(self.expression()?);
        self.expect(&TokenKind::Comma)?;
        let green = Box::new(self.expression()?);
        self.expect(&TokenKind::Comma)?;
        let blue = Box::new(self.expression()?);
        self.expect(&TokenKind::RightParen)?;
        self.end_of_line()?;

        Ok(ast::Node::Set(ast::Set {
            index,
            red,
            green,
            blue,
        }))
    }

    fn sleep_statement(&mut self) -> Result<ast::Node, Diagnostic> {
        self.advance();
        self.expect(&TokenKind::LeftParen)?;

        let delay = Box::new(self.expression()?);
        self.expect(&TokenKind::RightParen)?;
        self.end_of_line()?;

        Ok(ast::Node::Sleep(ast::Sleep { delay }))
    }

    fn assignment(&mut self, name: String) -> Result<ast::Node, Diagnostic> {
        let token = self.peek().clone();

        if BUILTINS.contains(&name.as_str()) {
            return Err(token
                .diagnostic(format!("'{}' is the name of a built in action", name))
                .with_hint("pick another name for the variable"));
        }

        self.advance();
        self.expect(&TokenKind::Assign)?;

        self.declare(&name);
        let value = Box::new(self.expression()?);
        self.end_of_line()?;

        Ok(ast::Node::SetVariable(ast::SetVariable {
            variable: name,
            value,
        }))
    }

    fn naked_statement(&mut self) -> Result<ast::Node, Diagnostic> {
        let value = Box::new(self.expression()?);
        self.end_of_line()?;

        Ok(ast::Node::Naked(ast::Naked { value }))
    }

    /// The indented run of statements that follows a ':'.
    fn block(&mut self) -> Result<ast::Node, Diagnostic> {
        self.expect(&TokenKind::Newline)?;

        if !self.at(&TokenKind::Indent) {
            return Err(self
                .peek()
                .diagnostic("this block is empty")
                .with_hint("indent at least one line under it"));
        }
        self.advance();

        let mut items = Vec::new();
        while !self.at(&TokenKind::Dedent) && !self.at(&TokenKind::Eof) {
            items.push(self.statement()?);
        }

        self.accept(&TokenKind::Dedent);

        if items.is_empty() {
            return Err(self
                .peek()
                .diagnostic("this block is empty")
                .with_hint("indent at least one line under it"));
        }

        Ok(block_node(items))
    }

    // --- expressions, loosest binding first ---

    fn expression(&mut self) -> Result<ast::Node, Diagnostic> {
        self.or_expression()
    }

    fn or_expression(&mut self) -> Result<ast::Node, Diagnostic> {
        let mut left = self.and_expression()?;

        while self.accept(&TokenKind::Or) {
            let right = self.and_expression()?;
            left = ast::Node::Logic(ast::Logic {
                op: ast::LogicOperator::Or,
                op1: Box::new(left),
                op2: Box::new(right),
            });
        }

        Ok(left)
    }

    fn and_expression(&mut self) -> Result<ast::Node, Diagnostic> {
        let mut left = self.not_expression()?;

        while self.accept(&TokenKind::And) {
            let right = self.not_expression()?;
            left = ast::Node::Logic(ast::Logic {
                op: ast::LogicOperator::And,
                op1: Box::new(left),
                op2: Box::new(right),
            });
        }

        Ok(left)
    }

    fn not_expression(&mut self) -> Result<ast::Node, Diagnostic> {
        if self.accept(&TokenKind::Not) {
            return Ok(ast::Node::Not(ast::Not {
                value: Box::new(self.not_expression()?),
            }));
        }

        self.comparison()
    }

    fn comparison(&mut self) -> Result<ast::Node, Diagnostic> {
        let left = self.sum()?;

        let op = match self.peek().kind {
            TokenKind::Equal => ast::CompareOperator::Eq,
            TokenKind::NotEqual => ast::CompareOperator::Neq,
            TokenKind::Less => ast::CompareOperator::Lt,
            TokenKind::LessEqual => ast::CompareOperator::Lte,
            TokenKind::Greater => ast::CompareOperator::Gt,
            TokenKind::GreaterEqual => ast::CompareOperator::Gte,
            _ => return Ok(left),
        };
        self.advance();

        let right = self.sum()?;

        // a < b < c reads as two separate comparisons here, which is not what
        // it means in Python, so it is refused rather than quietly misread.
        if matches!(
            self.peek().kind,
            TokenKind::Equal
                | TokenKind::NotEqual
                | TokenKind::Less
                | TokenKind::LessEqual
                | TokenKind::Greater
                | TokenKind::GreaterEqual
        ) {
            return Err(self
                .peek()
                .diagnostic("two comparisons in a row")
                .with_hint("join them with 'and', as in 'a < b and b < c'"));
        }

        Ok(ast::Node::Compare(ast::Compare {
            op,
            op1: Box::new(left),
            op2: Box::new(right),
        }))
    }

    fn sum(&mut self) -> Result<ast::Node, Diagnostic> {
        let mut left = self.product()?;

        loop {
            let op = match self.peek().kind {
                TokenKind::Plus => ast::ArithmeticOperator::Add,
                TokenKind::Minus => ast::ArithmeticOperator::Sub,
                _ => return Ok(left),
            };
            self.advance();

            let right = self.product()?;
            left = arithmetic(op, left, right);
        }
    }

    fn product(&mut self) -> Result<ast::Node, Diagnostic> {
        let mut left = self.factor()?;

        loop {
            let op = match self.peek().kind {
                TokenKind::Star => ast::ArithmeticOperator::Mul,
                TokenKind::Slash => ast::ArithmeticOperator::Div,
                TokenKind::Percent => ast::ArithmeticOperator::Mod,
                _ => return Ok(left),
            };
            self.advance();

            let right = self.factor()?;
            left = arithmetic(op, left, right);
        }
    }

    /// A minus sign binds looser than '**' on its left and tighter on its
    /// right, so '-2 ** 2' is -(2 ** 2), exactly as in Python.
    fn factor(&mut self) -> Result<ast::Node, Diagnostic> {
        if self.accept(&TokenKind::Minus) {
            let value = self.factor()?;

            // A plain negative number is one literal, not a subtraction.
            if let ast::Node::Literal(literal) = &value {
                return Ok(ast::Node::Literal(ast::Literal {
                    value: -literal.value,
                }));
            }

            return Ok(arithmetic(
                ast::ArithmeticOperator::Sub,
                ast::Node::Literal(ast::Literal { value: 0 }),
                value,
            ));
        }

        self.power()
    }

    fn power(&mut self) -> Result<ast::Node, Diagnostic> {
        let base = self.atom()?;

        if self.accept(&TokenKind::StarStar) {
            let exponent = self.factor()?;
            return Ok(arithmetic(ast::ArithmeticOperator::Pow, base, exponent));
        }

        Ok(base)
    }

    fn atom(&mut self) -> Result<ast::Node, Diagnostic> {
        let token = self.peek().clone();

        match &token.kind {
            TokenKind::Number(value) => {
                self.advance();
                Ok(ast::Node::Literal(ast::Literal { value: *value }))
            }
            TokenKind::True => {
                self.advance();
                Ok(ast::Node::LiteralBoolean(ast::LiteralBoolean { value: true }))
            }
            TokenKind::False => {
                self.advance();
                Ok(ast::Node::LiteralBoolean(ast::LiteralBoolean {
                    value: false,
                }))
            }
            TokenKind::LeftParen => {
                self.advance();
                let inner = self.expression()?;
                self.expect(&TokenKind::RightParen)?;
                Ok(inner)
            }
            TokenKind::Name(name) => {
                let name = name.clone();
                self.advance();
                self.call_or_variable(name, token)
            }
            _ => Err(token.diagnostic(format!(
                "expected something to calculate with, found {}",
                token.kind.describe()
            ))),
        }
    }

    fn call_or_variable(&mut self, name: String, token: Token) -> Result<ast::Node, Diagnostic> {
        let color = match name.as_str() {
            "red" => Some(ast::GetColor::Red),
            "green" => Some(ast::GetColor::Green),
            "blue" => Some(ast::GetColor::Blue),
            _ => None,
        };

        if let Some(color) = color {
            self.expect(&TokenKind::LeftParen)?;
            let index = Box::new(self.expression()?);
            self.expect(&TokenKind::RightParen)?;

            return Ok(ast::Node::Get(ast::Get { index, color }));
        }

        match name.as_str() {
            "len" => {
                self.expect(&TokenKind::LeftParen)?;
                self.expect(&TokenKind::RightParen)?;

                Ok(ast::Node::Len(ast::Len {}))
            }
            "rand" => {
                self.expect(&TokenKind::LeftParen)?;
                let min = Box::new(self.expression()?);
                self.expect(&TokenKind::Comma)?;
                let max = Box::new(self.expression()?);
                self.expect(&TokenKind::RightParen)?;

                Ok(ast::Node::Rand(ast::Rand { min, max }))
            }
            "constrain" => {
                self.expect(&TokenKind::LeftParen)?;
                let value = Box::new(self.expression()?);
                self.expect(&TokenKind::Comma)?;
                let low = Box::new(self.expression()?);
                self.expect(&TokenKind::Comma)?;
                let high = Box::new(self.expression()?);
                self.expect(&TokenKind::RightParen)?;

                Ok(ast::Node::Between(ast::Between { value, low, high }))
            }
            "set" | "sleep" => Err(token
                .diagnostic(format!("'{}' does not give back a value", name))
                .with_hint("put it on a line of its own")),
            "range" => Err(token
                .diagnostic("'range' only belongs in a 'for' line")
                .with_hint("for i in range(0, 10, 1):")),
            _ => {
                self.declare(&name);
                Ok(ast::Node::GetVariable(ast::GetVariable { variable: name }))
            }
        }
    }

    // --- plumbing ---

    fn declare(&mut self, name: &str) {
        if self.declared.insert(name.to_string()) {
            self.variables.push(name.to_string());
        }
    }

    fn variable_name(&mut self) -> Result<String, Diagnostic> {
        let token = self.peek().clone();

        match &token.kind {
            TokenKind::Name(name) if !BUILTINS.contains(&name.as_str()) => {
                let name = name.clone();
                self.advance();
                Ok(name)
            }
            TokenKind::Name(name) => Err(token
                .diagnostic(format!("'{}' is the name of a built in action", name))
                .with_hint("pick another name for the variable")),
            _ => Err(token.diagnostic(format!(
                "expected the name of a variable, found {}",
                token.kind.describe()
            ))),
        }
    }

    fn expect_builtin(&mut self, expected: &str) -> Result<(), Diagnostic> {
        let token = self.peek().clone();

        match &token.kind {
            TokenKind::Name(name) if name == expected => {
                self.advance();
                Ok(())
            }
            _ => Err(token.diagnostic(format!(
                "expected '{}', found {}",
                expected,
                token.kind.describe()
            ))),
        }
    }

    fn end_of_line(&mut self) -> Result<(), Diagnostic> {
        if self.at(&TokenKind::Eof) {
            return Ok(());
        }

        self.expect(&TokenKind::Newline)
    }

    fn expect(&mut self, kind: &TokenKind) -> Result<(), Diagnostic> {
        if self.at(kind) {
            self.advance();
            return Ok(());
        }

        let token = self.peek();

        Err(token.diagnostic(format!(
            "expected {}, found {}",
            kind.describe(),
            token.kind.describe()
        )))
    }

    fn accept(&mut self, kind: &TokenKind) -> bool {
        if self.at(kind) {
            self.advance();
            return true;
        }

        false
    }

    fn at(&self, kind: &TokenKind) -> bool {
        &self.peek().kind == kind
    }

    fn peek(&self) -> &Token {
        self.peek_at(0)
    }

    fn peek_at(&self, ahead: usize) -> &Token {
        let index = (self.position + ahead).min(self.tokens.len() - 1);

        &self.tokens[index]
    }

    fn advance(&mut self) {
        if self.position + 1 < self.tokens.len() {
            self.position += 1;
        }
    }
}

fn arithmetic(op: ast::ArithmeticOperator, op1: ast::Node, op2: ast::Node) -> ast::Node {
    ast::Node::Arithmetic(ast::Arithmetic {
        op,
        op1: Box::new(op1),
        op2: Box::new(op2),
    })
}

/// One statement stands alone; several become a sequence. This matches what the
/// block generator emits, which the differential test relies on.
fn block_node(mut items: Vec<ast::Node>) -> ast::Node {
    if items.len() == 1 {
        return items.pop().expect("just checked the length");
    }

    ast::Node::Sequence(ast::Sequence {
        items: items.into_iter().map(Box::new).collect(),
    })
}
