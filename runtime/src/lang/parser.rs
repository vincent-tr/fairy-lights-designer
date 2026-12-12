use std::collections::HashSet;

use crate::compiler::ast;

use super::lexer::{Token, TokenKind};
use super::Diagnostic;

/// Names the language owns. A program may call them but never reuse them.
const BUILTINS: [&str; 9] = [
    "set", "sleep", "len", "red", "green", "blue", "rand", "constrain", "range",
];

/// What a call site needs back from the function it calls.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wanted {
    /// The call is a line of its own, so whatever it gives back is dropped.
    Nothing,
    /// The call stands in an expression, or feeds an 'a, b = ...' line.
    Values(usize),
}

struct Definition {
    name: String,
    parameters: Vec<String>,
    /// How many values each of its 'return' lines gives back.
    returns: usize,
    /// Whether every way out of it goes through a 'return'.
    always_returns: bool,
}

struct CallSite {
    name: String,
    token: Token,
    arguments: usize,
    wanted: Wanted,
    /// The function this call sits in, which is what tells a loop of calls.
    caller: Option<String>,
}

/// The parameters of the function being read, and the names it has set so
/// far. Anything else it mentions has to be one of the program's own
/// variables, which is only known once the whole program has been read.
struct FunctionScope {
    name: String,
    known: HashSet<String>,
}

struct OutsideName {
    name: String,
    token: Token,
}

pub struct Parser<'a> {
    tokens: &'a [Token],
    position: usize,
    variables: Vec<String>,
    declared: HashSet<String>,
    definitions: Vec<Definition>,
    calls: Vec<CallSite>,
    scope: Option<FunctionScope>,
    outside_names: Vec<OutsideName>,
    returns_seen: Option<usize>,
    loop_depth: usize,
}

impl<'a> Parser<'a> {
    pub fn new(tokens: &'a [Token]) -> Self {
        Self {
            tokens,
            position: 0,
            variables: Vec::new(),
            declared: HashSet::new(),
            definitions: Vec::new(),
            calls: Vec::new(),
            scope: None,
            outside_names: Vec::new(),
            returns_seen: None,
            loop_depth: 0,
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

        if items.iter().all(|item| matches!(item.inner(), ast::Node::Def(_))) {
            return Err(
                Diagnostic::new(1, 1, 1, "this program only holds functions, so it does nothing")
                    .with_hint("add a line that calls one of them"),
            );
        }

        self.validate()?;

        Ok(ast::Program {
            variables: self.variables,
            body: block_node(items),
        })
    }

    // --- statements ---

    /// Every statement remembers the line it was written on, which is what
    /// lets the stepper say where the program has got to.
    fn statement(&mut self) -> Result<ast::Node, Diagnostic> {
        let line = self.peek().line;
        let body = Box::new(self.statement_body()?);

        Ok(ast::Node::AtLine(ast::AtLine { line, body }))
    }

    fn statement_body(&mut self) -> Result<ast::Node, Diagnostic> {
        match &self.peek().kind {
            TokenKind::Def => self.def_statement(),
            TokenKind::Return => self.return_statement(),
            TokenKind::If => self.if_statement(),
            TokenKind::While => self.condition_loop(true),
            TokenKind::Until => self.condition_loop(false),
            TokenKind::Repeat => self.repeat_statement(),
            TokenKind::For => self.for_statement(),
            TokenKind::Break => self.jump_statement(true),
            TokenKind::Continue => self.jump_statement(false),
            TokenKind::Name(name) => {
                let name = name.clone();
                let builtin = BUILTINS.contains(&name.as_str());

                match (name.as_str(), &self.peek_at(1).kind) {
                    ("set", TokenKind::LeftParen) => self.set_statement(),
                    ("sleep", TokenKind::LeftParen) => self.sleep_statement(),
                    (_, TokenKind::Assign) => self.assignment(name),
                    (_, TokenKind::Comma) => self.tuple_assignment(),
                    (_, TokenKind::LeftParen) if !builtin => self.call_statement(name),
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

    fn jump_statement(&mut self, is_break: bool) -> Result<ast::Node, Diagnostic> {
        let token = self.peek().clone();
        self.advance();
        self.end_of_line()?;

        if self.loop_depth == 0 {
            let word = if is_break { "break" } else { "continue" };

            return Err(token
                .diagnostic(format!("'{}' only works inside a loop", word))
                .with_hint("put it inside a 'while', 'until', 'repeat' or 'for'"));
        }

        Ok(if is_break {
            ast::Node::Break(ast::Break {})
        } else {
            ast::Node::Continue(ast::Continue {})
        })
    }

    fn def_statement(&mut self) -> Result<ast::Node, Diagnostic> {
        let token = self.peek().clone();
        self.expect(&TokenKind::Def)?;

        if self.scope.is_some() {
            return Err(token
                .diagnostic("a function cannot be written inside another one")
                .with_hint("move it out to the left margin"));
        }

        let name = self.function_name()?;

        if self.definitions.iter().any(|definition| definition.name == name) {
            return Err(token
                .diagnostic(format!("there is already a function called '{}'", name))
                .with_hint("give this one another name"));
        }

        let parameters = self.parameter_list()?;
        self.expect(&TokenKind::Colon)?;

        // The body is parsed in its own world: its own names, and no loop of
        // the caller's to break out of.
        let outer_depth = self.loop_depth;
        self.loop_depth = 0;
        self.returns_seen = None;
        self.scope = Some(FunctionScope {
            name: name.clone(),
            known: parameters.iter().cloned().collect(),
        });

        let body = self.block()?;

        self.scope = None;
        self.loop_depth = outer_depth;

        self.definitions.push(Definition {
            name: name.clone(),
            parameters: parameters.clone(),
            returns: self.returns_seen.unwrap_or(0),
            always_returns: always_returns(&body),
        });

        Ok(ast::Node::Def(ast::Def {
            name,
            parameters,
            body: Box::new(body),
        }))
    }

    fn parameter_list(&mut self) -> Result<Vec<String>, Diagnostic> {
        self.expect(&TokenKind::LeftParen)?;

        let mut parameters: Vec<String> = Vec::new();

        while !self.at(&TokenKind::RightParen) {
            let token = self.peek().clone();
            let parameter = self.variable_name()?;

            if parameters.contains(&parameter) {
                return Err(token
                    .diagnostic(format!("'{}' is named twice here", parameter))
                    .with_hint("give each one its own name"));
            }

            parameters.push(parameter);

            if !self.accept(&TokenKind::Comma) {
                break;
            }
        }

        self.expect(&TokenKind::RightParen)?;

        Ok(parameters)
    }

    fn return_statement(&mut self) -> Result<ast::Node, Diagnostic> {
        let token = self.peek().clone();
        self.expect(&TokenKind::Return)?;

        if self.scope.is_none() {
            return Err(token
                .diagnostic("'return' only works inside a function")
                .with_hint("the program itself runs to the end on its own"));
        }

        let mut values = Vec::new();

        while !self.at(&TokenKind::Newline) && !self.at(&TokenKind::Eof) {
            values.push(Box::new(self.expression()?));

            if !self.accept(&TokenKind::Comma) {
                break;
            }
        }

        self.end_of_line()?;

        if let Some(seen) = self.returns_seen {
            if seen != values.len() {
                return Err(token
                    .diagnostic(format!(
                        "this 'return' gives back {}, another one gives back {}",
                        count_of_values(values.len()),
                        count_of_values(seen)
                    ))
                    .with_hint("every 'return' in a function has to give back the same number"));
            }
        }

        self.returns_seen = Some(values.len());

        Ok(ast::Node::Return(ast::Return { values }))
    }

    fn call_statement(&mut self, name: String) -> Result<ast::Node, Diagnostic> {
        let token = self.peek().clone();
        self.advance();

        let call = self.call_arguments(name, token, Wanted::Nothing)?;
        self.end_of_line()?;

        Ok(ast::Node::Naked(ast::Naked {
            value: Box::new(call),
        }))
    }

    fn tuple_assignment(&mut self) -> Result<ast::Node, Diagnostic> {
        let mut variables = Vec::new();

        loop {
            let token = self.peek().clone();
            let variable = self.variable_name()?;

            if variables.contains(&variable) {
                return Err(token
                    .diagnostic(format!("'{}' is on this line twice", variable))
                    .with_hint("give each one its own name"));
            }

            variables.push(variable);

            if !self.accept(&TokenKind::Comma) {
                break;
            }
        }

        self.expect(&TokenKind::Assign)?;

        let token = self.peek().clone();
        let value = self.expression()?;
        self.end_of_line()?;

        if !matches!(value, ast::Node::Call(_)) {
            return Err(token
                .diagnostic("only a function gives back several things at once")
                .with_hint("put one name on the left of the '='"));
        }

        // The call registered itself as wanting one value while it was being
        // parsed, and it is the last one to have finished.
        if let Some(call) = self.calls.last_mut() {
            call.wanted = Wanted::Values(variables.len());
        }

        for variable in &variables {
            self.declare(variable);
        }

        Ok(ast::Node::SetVariables(ast::SetVariables {
            variables,
            value: Box::new(value),
        }))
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
        let body = Box::new(self.loop_block()?);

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
        let body = Box::new(self.loop_block()?);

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
        let body = Box::new(self.loop_block()?);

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

    /// The body of a loop, which is the only place 'break' and 'continue' mean
    /// anything.
    fn loop_block(&mut self) -> Result<ast::Node, Diagnostic> {
        self.loop_depth += 1;
        let body = self.block();
        self.loop_depth -= 1;

        body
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
            _ if self.at(&TokenKind::LeftParen) => {
                self.call_arguments(name, token, Wanted::Values(1))
            }
            _ => {
                match &self.scope {
                    // A function reaches the program's variables, and they are
                    // not all known yet, so this waits for the end.
                    Some(scope) if !scope.known.contains(&name) => {
                        self.outside_names.push(OutsideName {
                            name: name.clone(),
                            token,
                        });
                    }
                    Some(_) => {}
                    None => self.declare(&name),
                }

                Ok(ast::Node::GetVariable(ast::GetVariable { variable: name }))
            }
        }
    }

    fn call_arguments(
        &mut self,
        name: String,
        token: Token,
        wanted: Wanted,
    ) -> Result<ast::Node, Diagnostic> {
        self.expect(&TokenKind::LeftParen)?;

        let mut arguments = Vec::new();

        while !self.at(&TokenKind::RightParen) {
            arguments.push(Box::new(self.expression()?));

            if !self.accept(&TokenKind::Comma) {
                break;
            }
        }

        self.expect(&TokenKind::RightParen)?;

        self.calls.push(CallSite {
            name: name.clone(),
            token,
            arguments: arguments.len(),
            wanted,
            caller: self.scope.as_ref().map(|scope| scope.name.clone()),
        });

        Ok(ast::Node::Call(ast::Call { name, arguments }))
    }

    // --- checks that need the whole program ---

    /// Functions are checked once everything has been read, so that a call may
    /// stand above the 'def' it names.
    fn validate(&self) -> Result<(), Diagnostic> {
        for outside in &self.outside_names {
            if self.variables.contains(&outside.name) {
                continue;
            }

            return Err(outside
                .token
                .diagnostic(format!(
                    "nothing called '{}' is ever set in this program",
                    outside.name
                ))
                .with_hint("set it above, or pass it in between the brackets"));
        }

        for call in &self.calls {
            let definition = self
                .definitions
                .iter()
                .find(|definition| definition.name == call.name)
                .ok_or_else(|| {
                    call.token
                        .diagnostic(format!("there is no function called '{}'", call.name))
                        .with_hint(format!(
                            "write 'def {}(...):' above, or check the spelling",
                            call.name
                        ))
                })?;

            if call.arguments != definition.parameters.len() {
                return Err(call
                    .token
                    .diagnostic(format!(
                        "'{}' wants {}, and this line gives it {}",
                        call.name,
                        count_of_arguments(definition.parameters.len()),
                        count_of_arguments(call.arguments)
                    ))
                    .with_hint(format!("it was written as 'def {}({})'", call.name, definition.parameters.join(", "))));
            }

            let Wanted::Values(wanted) = call.wanted else {
                continue;
            };

            if definition.returns == 0 {
                return Err(call
                    .token
                    .diagnostic(format!("'{}' does not give anything back", call.name))
                    .with_hint("put a 'return' in it, or call it on a line of its own"));
            }

            if !definition.always_returns {
                return Err(call
                    .token
                    .diagnostic(format!("'{}' does not always give something back", call.name))
                    .with_hint("add a 'return' at the end of it"));
            }

            if definition.returns != wanted {
                return Err(call
                    .token
                    .diagnostic(format!(
                        "'{}' gives back {}, and this line wants {}",
                        call.name,
                        count_of_values(definition.returns),
                        count_of_values(wanted)
                    ))
                    .with_hint("match the number of names on the left to the 'return'"));
            }
        }

        self.check_for_a_circle_of_calls()
    }

    /// Call sites are written out where they are called, so a function that
    /// ends up calling itself would never stop being written out.
    fn check_for_a_circle_of_calls(&self) -> Result<(), Diagnostic> {
        for definition in &self.definitions {
            let mut seen = HashSet::new();
            let mut pending = vec![definition.name.clone()];

            while let Some(current) = pending.pop() {
                let inside = self
                    .calls
                    .iter()
                    .filter(|call| call.caller.as_deref() == Some(current.as_str()));

                for call in inside {
                    if call.name == definition.name {
                        return Err(call
                            .token
                            .diagnostic(format!("'{}' ends up calling itself", definition.name))
                            .with_hint("the lights cannot do that; use a loop instead"));
                    }

                    if seen.insert(call.name.clone()) {
                        pending.push(call.name.clone());
                    }
                }
            }
        }

        Ok(())
    }

    // --- plumbing ---

    fn declare(&mut self, name: &str) {
        if let Some(scope) = &mut self.scope {
            scope.known.insert(name.to_string());
            return;
        }

        if self.declared.insert(name.to_string()) {
            self.variables.push(name.to_string());
        }
    }

    fn function_name(&mut self) -> Result<String, Diagnostic> {
        let token = self.peek().clone();

        match &token.kind {
            TokenKind::Name(name) if !BUILTINS.contains(&name.as_str()) => {
                let name = name.clone();
                self.advance();
                Ok(name)
            }
            TokenKind::Name(name) => Err(token
                .diagnostic(format!("'{}' is the name of a built in action", name))
                .with_hint("pick another name for the function")),
            _ => Err(token.diagnostic(format!(
                "expected the name of the function, found {}",
                token.kind.describe()
            ))),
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

/// True when every way out of the body goes through a 'return'.
fn always_returns(node: &ast::Node) -> bool {
    match node {
        ast::Node::AtLine(at_line) => always_returns(&at_line.body),
        ast::Node::Return(_) => true,
        ast::Node::Sequence(sequence) => sequence.items.iter().any(|item| always_returns(item)),
        ast::Node::If(if_) => {
            let has_else = if_
                .branches
                .last()
                .is_some_and(|branch| branch.condition.is_none());

            has_else
                && if_
                    .branches
                    .iter()
                    .all(|branch| always_returns(&branch.body))
        }
        _ => false,
    }
}

fn count_of_values(count: usize) -> String {
    match count {
        0 => "nothing".into(),
        1 => "one value".into(),
        _ => format!("{} values", count),
    }
}

fn count_of_arguments(count: usize) -> String {
    match count {
        0 => "nothing".into(),
        1 => "1 thing".into(),
        _ => format!("{} things", count),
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
