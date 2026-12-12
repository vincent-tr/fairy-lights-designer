use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use super::{Transformer, VariableAllocator};
use anyhow::Result;

use super::ast;

/// How deep one call may sit inside another. The parser already refuses a
/// circle of calls, so this only catches a program built by hand.
const MAX_DEPTH: usize = 32;

/// Lifts the function definitions out of the program, leaving the lines that
/// actually run.
pub fn take_definitions(body: &mut ast::Node) -> HashMap<String, ast::Def> {
    let mut definitions = HashMap::new();

    if let ast::Node::Sequence(sequence) = body {
        sequence.items.retain(|item| {
            let ast::Node::Def(def) = item.inner() else {
                return true;
            };

            definitions.insert(def.name.clone(), def.clone());
            false
        });
    }

    definitions
}

/// Writes the body of every called function out where it is called. The VM
/// has no call stack, so this is what a call is.
pub struct Inliner<'a> {
    definitions: &'a HashMap<String, ast::Def>,
    /// The program's own variables. A function shares these; every other name
    /// in it belongs to the one call being written out.
    globals: &'a HashSet<String>,
    variable_allocator: &'a RefCell<VariableAllocator<'a>>,
    depth: usize,
}

impl<'a> Inliner<'a> {
    pub fn new(
        definitions: &'a HashMap<String, ast::Def>,
        globals: &'a HashSet<String>,
        variable_allocator: &'a RefCell<VariableAllocator<'a>>,
    ) -> Self {
        Self {
            definitions,
            globals,
            variable_allocator,
            depth: 0,
        }
    }

    /// The lines that stand in for one call, and the variables its 'return'
    /// lines write to.
    fn expand(&mut self, call: &ast::Call) -> Result<(Vec<Box<ast::Node>>, Vec<String>)> {
        if self.depth >= MAX_DEPTH {
            anyhow::bail!("Calls nested more than {} deep", MAX_DEPTH);
        }

        let def = self
            .definitions
            .get(&call.name)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("There is no function called '{}'", call.name))?;

        if def.parameters.len() != call.arguments.len() {
            anyhow::bail!(
                "'{}' wants {} arguments and got {}",
                call.name,
                def.parameters.len(),
                call.arguments.len()
            );
        }

        let mut names = HashMap::new();
        let mut items = Vec::new();

        // The arguments belong to the caller, so they are inlined there and
        // read before anything of the function's own is written.
        for (parameter, argument) in def.parameters.iter().zip(call.arguments.iter()) {
            let mut argument = argument.clone();
            self.transform_inplace(&mut argument)?;

            let slot = self.allocate_named(&call.name, parameter);
            names.insert(parameter.clone(), slot.clone());

            items.push(Box::new(set_variable(slot, argument)));
        }

        // Every call starts with blank names of its own, so calling the same
        // function twice cannot carry anything over from the first time. A
        // name the program itself holds is left alone: it is the same one.
        for local in assigned_names(&def.body) {
            if names.contains_key(&local) || self.globals.contains(&local) {
                continue;
            }

            let slot = self.allocate_named(&call.name, &local);
            names.insert(local, slot.clone());

            items.push(Box::new(set_variable(
                slot,
                Box::new(ast::Node::Literal(ast::Literal { value: 0 })),
            )));
        }

        let results: Vec<String> = (0..returned_count(&def.body))
            .map(|_| self.allocate())
            .collect();

        let mut body = def.body;
        Rename::new(&names).transform_inplace(&mut body)?;

        self.depth += 1;
        let inlined = self.transform_inplace(&mut body);
        self.depth -= 1;
        inlined?;

        items.push(Box::new(ast::Node::Inlined(ast::Inlined {
            results: results.clone(),
            body,
        })));

        Ok((items, results))
    }

    fn allocate(&self) -> String {
        self.variable_allocator.borrow_mut().new_variable()
    }

    fn allocate_named(&self, function: &str, name: &str) -> String {
        self.variable_allocator
            .borrow_mut()
            .new_named_variable(&format!("{function}.{name}"))
    }
}

impl Transformer for Inliner<'_> {
    /// A call on a line of its own leaves nothing behind, so it loses the
    /// Pop that a naked value would need.
    fn transform_naked(&mut self, mut naked: ast::Naked) -> Result<ast::Node> {
        let ast::Node::Call(call) = naked.value.inner() else {
            self.transform_inplace(&mut naked.value)?;

            return Ok(ast::Node::Naked(naked));
        };

        let (items, _) = self.expand(call)?;

        Ok(ast::Node::Sequence(ast::Sequence { items }))
    }

    fn transform_call(&mut self, call: ast::Call) -> Result<ast::Node> {
        let (mut items, results) = self.expand(&call)?;

        let [result] = results.as_slice() else {
            anyhow::bail!(
                "'{}' gives back {} values, and one was wanted here",
                call.name,
                results.len()
            );
        };

        items.push(Box::new(get_variable(result)));

        Ok(ast::Node::Sequence(ast::Sequence { items }))
    }

    fn transform_set_variables(&mut self, set_variables: ast::SetVariables) -> Result<ast::Node> {
        let ast::Node::Call(call) = set_variables.value.inner() else {
            anyhow::bail!("Only a call gives back several values at once");
        };

        let (mut items, results) = self.expand(call)?;

        if results.len() != set_variables.variables.len() {
            anyhow::bail!(
                "'{}' gives back {} values, and {} were wanted here",
                call.name,
                results.len(),
                set_variables.variables.len()
            );
        }

        for (variable, result) in set_variables.variables.iter().zip(results.iter()) {
            items.push(Box::new(set_variable(
                variable.clone(),
                Box::new(get_variable(result)),
            )));
        }

        Ok(ast::Node::Sequence(ast::Sequence { items }))
    }

    fn transform_def(&mut self, def: ast::Def) -> Result<ast::Node> {
        anyhow::bail!("'{}' is defined somewhere it cannot be", def.name);
    }
}

/// Gives the names inside one written-out call their own slots, so two calls
/// to the same function never share anything.
struct Rename<'a> {
    names: &'a HashMap<String, String>,
}

impl<'a> Rename<'a> {
    fn new(names: &'a HashMap<String, String>) -> Self {
        Self { names }
    }

    fn rename(&self, name: &mut String) {
        if let Some(renamed) = self.names.get(name) {
            *name = renamed.clone();
        }
    }
}

impl Transformer for Rename<'_> {
    fn transform_get_variable(&mut self, mut get_variable: ast::GetVariable) -> Result<ast::Node> {
        self.rename(&mut get_variable.variable);

        Ok(ast::Node::GetVariable(get_variable))
    }

    fn transform_set_variable(&mut self, mut set_variable: ast::SetVariable) -> Result<ast::Node> {
        self.transform_inplace(&mut set_variable.value)?;
        self.rename(&mut set_variable.variable);

        Ok(ast::Node::SetVariable(set_variable))
    }

    fn transform_set_variables(
        &mut self,
        mut set_variables: ast::SetVariables,
    ) -> Result<ast::Node> {
        self.transform_inplace(&mut set_variables.value)?;

        for variable in set_variables.variables.iter_mut() {
            self.rename(variable);
        }

        Ok(ast::Node::SetVariables(set_variables))
    }

    fn transform_for(&mut self, mut for_: ast::For) -> Result<ast::Node> {
        self.transform_inplace(&mut for_.from)?;
        self.transform_inplace(&mut for_.to)?;
        self.transform_inplace(&mut for_.by)?;
        self.transform_inplace(&mut for_.body)?;
        self.rename(&mut for_.variable);

        Ok(ast::Node::For(for_))
    }
}

/// Every name the body writes to, in the order they first appear.
fn assigned_names(body: &ast::Node) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();

    let mut remember = |name: &String| {
        if !names.contains(name) {
            names.push(name.clone());
        }
    };

    walk(body, &mut |node| match node {
        ast::Node::SetVariable(set_variable) => remember(&set_variable.variable),
        ast::Node::SetVariables(set_variables) => {
            for variable in &set_variables.variables {
                remember(variable);
            }
        }
        ast::Node::For(for_) => remember(&for_.variable),
        _ => {}
    });

    names
}

/// How many values the body gives back. The parser has already refused a body
/// whose 'return' lines disagree.
fn returned_count(body: &ast::Node) -> usize {
    let mut count = 0;

    walk(body, &mut |node| {
        if let ast::Node::Return(return_) = node {
            count = count.max(return_.values.len());
        }
    });

    count
}

fn walk<'a>(node: &'a ast::Node, visit: &mut impl FnMut(&'a ast::Node)) {
    visit(node);

    match node {
        ast::Node::Sequence(sequence) => {
            for item in &sequence.items {
                walk(item, visit);
            }
        }
        ast::Node::Naked(naked) => walk(&naked.value, visit),
        ast::Node::Compare(compare) => {
            walk(&compare.op1, visit);
            walk(&compare.op2, visit);
        }
        ast::Node::Logic(logic) => {
            walk(&logic.op1, visit);
            walk(&logic.op2, visit);
        }
        ast::Node::Not(not) => walk(&not.value, visit),
        ast::Node::If(if_) => {
            for branch in &if_.branches {
                if let Some(condition) = &branch.condition {
                    walk(condition, visit);
                }
                walk(&branch.body, visit);
            }
        }
        ast::Node::Repeat(repeat) => {
            walk(&repeat.times, visit);
            walk(&repeat.body, visit);
        }
        ast::Node::Until(until) => {
            walk(&until.condition, visit);
            walk(&until.body, visit);
        }
        ast::Node::While(while_) => {
            walk(&while_.condition, visit);
            walk(&while_.body, visit);
        }
        ast::Node::For(for_) => {
            walk(&for_.from, visit);
            walk(&for_.to, visit);
            walk(&for_.by, visit);
            walk(&for_.body, visit);
        }
        ast::Node::Loop(loop_) => walk(&loop_.body, visit),
        ast::Node::Def(def) => walk(&def.body, visit),
        ast::Node::Call(call) => {
            for argument in &call.arguments {
                walk(argument, visit);
            }
        }
        ast::Node::Return(return_) => {
            for value in &return_.values {
                walk(value, visit);
            }
        }
        ast::Node::Inlined(inlined) => walk(&inlined.body, visit),
        ast::Node::AtLine(at_line) => walk(&at_line.body, visit),
        ast::Node::Arithmetic(arithmetic) => {
            walk(&arithmetic.op1, visit);
            walk(&arithmetic.op2, visit);
        }
        ast::Node::Between(between) => {
            walk(&between.value, visit);
            walk(&between.low, visit);
            walk(&between.high, visit);
        }
        ast::Node::Rand(rand) => {
            walk(&rand.min, visit);
            walk(&rand.max, visit);
        }
        ast::Node::SetVariable(set_variable) => walk(&set_variable.value, visit),
        ast::Node::SetVariables(set_variables) => walk(&set_variables.value, visit),
        ast::Node::Get(get) => walk(&get.index, visit),
        ast::Node::Set(set) => {
            walk(&set.index, visit);
            walk(&set.red, visit);
            walk(&set.green, visit);
            walk(&set.blue, visit);
        }
        ast::Node::Sleep(sleep) => walk(&sleep.delay, visit),
        ast::Node::Break(_)
        | ast::Node::Continue(_)
        | ast::Node::Literal(_)
        | ast::Node::LiteralBoolean(_)
        | ast::Node::GetVariable(_)
        | ast::Node::Len(_) => {}
    }
}

fn set_variable(variable: String, value: Box<ast::Node>) -> ast::Node {
    ast::Node::SetVariable(ast::SetVariable { variable, value })
}

fn get_variable(variable: &str) -> ast::Node {
    ast::Node::GetVariable(ast::GetVariable {
        variable: variable.to_string(),
    })
}
