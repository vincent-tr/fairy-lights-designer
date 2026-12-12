pub(crate) mod ast;
mod code_gen;
mod loop_manager;
mod return_manager;
mod transformers;
mod variables;

use std::collections::HashMap;
use std::mem::size_of;

use code_gen::{CodeGen, Updateable};
use log::info;
use loop_manager::LoopManagerStack;
use return_manager::ReturnManagerStack;
use variables::Variables;

use crate::vm::{executable::{Executable, OpCode}, i24::i24};

use anyhow::Result;
use ast::Program;

const STACK_SIZE: u32 = 100;

/// Characters an ESPHome text entity holds, which is how a program reaches the
/// lights. See max_length in the fairy_lights component's text.py.
const TEXT_LIMIT: usize = 4096;

/// Base64 without padding writes four characters for every three bytes.
const BYTE_LIMIT: usize = TEXT_LIMIT / 4 * 3;

/// Magic, CRC, stack size and locals size, one u32 each, ahead of the steps.
const HEADER_BYTES: usize = 4 * size_of::<u32>();

/// Steps a program may have. Only the message uses it; the check itself
/// measures the compiled text.
const MAX_OPCODES: usize = (BYTE_LIMIT - HEADER_BYTES) / size_of::<OpCode>();

/// What the stepper needs beside the program itself.
pub struct Stepping {
    pub text: String,

    /// Where each run of steps came from, as (first step, source line). A
    /// step's line is the one in the last pair at or before it. Empty for a
    /// blocks program, which has no lines to point at.
    pub lines: Vec<(usize, u32)>,

    /// The variables worth showing, in the order the program names them.
    pub variables: Vec<Variable>,
}

/// A variable the stepper shows, and the slot to read it from.
pub struct Variable {
    pub name: String,
    pub slot: usize,
}

/// The name to show for a slot, or nothing for a slot the program never
/// named. A function's own slots are written '$$function.name#7', where the
/// number only keeps two calls of the same function apart.
fn shown_name(slot: &str) -> Option<String> {
    let Some(rest) = slot.strip_prefix("$$") else {
        return Some(slot.to_string());
    };

    if rest.starts_with("var_") {
        return None;
    }

    Some(rest.split('#').next().unwrap_or(rest).to_string())
}

pub fn compile(input: &str) -> Result<String> {
    compile_program(serde_json::from_str(input)?)
}

pub fn compile_program(program: Program) -> Result<String> {
    Ok(compile_for_stepping(program)?.text)
}

pub fn compile_for_stepping(mut program: Program) -> Result<Stepping> {
    info!("Got input program:\n{}", program);

    transformers::transform(&mut program)?;

    info!("After transformations:\n{}", program);

    let variables = Variables::new(program.variables)?;
    let mut compiler = Compiler::new(variables);

    compiler.node(&program.body)?;

    let lines = compiler.lines.clone();
    let variables = named_variables(compiler.variables.names());
    let exec = compiler.generate()?;

    info!("Compiled into executable:\n{}", exec);

    let text = exec.to_text();

    // Over this the device logs that the value is too long, drops it and keeps
    // running the previous program, which looks like nothing happening.
    if text.len() > TEXT_LIMIT {
        anyhow::bail!(
            "This program is too big for the lights: {} steps, and {} is the most that fit. \
             Make it shorter, or put the repeated part in a loop.",
            exec.code().len(),
            MAX_OPCODES
        );
    }

    Ok(Stepping {
        text,
        lines,
        variables,
    })
}

/// Two calls of one function hold their own copies of its names, so the
/// second is numbered rather than hidden: the one that moves is the one
/// the program is inside.
fn named_variables(slots: &[String]) -> Vec<Variable> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut variables = Vec::new();

    for (slot, name) in slots.iter().enumerate().filter_map(|(slot, name)| {
        shown_name(name).map(|name| (slot, name))
    }) {
        let count = seen.entry(name.clone()).or_insert(0);
        *count += 1;

        let name = if *count == 1 { name } else { format!("{name} ({count})") };

        variables.push(Variable { name, slot });
    }

    variables
}

struct Compiler {
    code: CodeGen,
    variables: Variables,
    loop_manager_stack: LoopManagerStack,
    return_manager_stack: ReturnManagerStack,
    lines: Vec<(usize, u32)>,
}

impl Compiler {
    pub fn new(variables: Variables) -> Self {
        Compiler {
            code: CodeGen::new(),
            variables,
            loop_manager_stack: LoopManagerStack::new(),
            return_manager_stack: ReturnManagerStack::new(),
            lines: Vec::new(),
        }
    }

    pub fn generate(self) -> Result<Executable> {
        self.loop_manager_stack.end()?;
        self.return_manager_stack.end()?;

        Ok(Executable::new(
            STACK_SIZE as u32,
            self.variables.len() as u32,
            self.code.build(),
        ))
    }

    pub fn node(&mut self, node: &ast::Node) -> Result<()> {
        match node {
            ast::Node::Sequence(sequence) => self.sequence(sequence),
            ast::Node::Naked(naked) => self.naked(naked),
            ast::Node::Compare(compare) => self.compare(compare),
            ast::Node::Logic(logic) => self.logic(logic),
            ast::Node::Not(not) => self.not(not),
            ast::Node::LiteralBoolean(literal_boolean) => self.literal_boolean(literal_boolean),
            ast::Node::If(if_) => self.if_(if_),
            ast::Node::Loop(loop_) => self.loop_(loop_),
            ast::Node::Break(break_) => self.break_(break_),
            ast::Node::Continue(continue_) => self.continue_(continue_),
            ast::Node::Inlined(inlined) => self.inlined(inlined),
            ast::Node::AtLine(at_line) => self.at_line(at_line),
            ast::Node::Return(return_) => self.return_(return_),
            ast::Node::Literal(literal) => self.literal(literal),
            ast::Node::Arithmetic(arithmetic) => self.arithmetic(arithmetic),
            ast::Node::Rand(rand) => self.rand(rand),
            ast::Node::GetVariable(get_variable) => self.get_variable(get_variable),
            ast::Node::SetVariable(set_variable) => self.set_variable(set_variable),
            ast::Node::Len(len) => self.len(len),
            ast::Node::Get(get) => self.get(get),
            ast::Node::Set(set) => self.set(set),
            ast::Node::Sleep(sleep) => self.sleep(sleep),
            _ => {
                anyhow::bail!("Unexpected node: {:?}", node);
            }
        }
    }

    fn sequence(&mut self, sequence: &ast::Sequence) -> Result<()> {
        for node in sequence.items.iter() {
            self.node(node)?;
        }

        Ok(())
    }

    fn naked(&mut self, naked: &ast::Naked) -> Result<()> {
        self.node(&naked.value)?;
        self.code.emit(OpCode::Pop);

        Ok(())
    }

    fn compare(&mut self, compare: &ast::Compare) -> Result<()> {
        self.node(&compare.op1)?;
        self.node(&compare.op2)?;

        match compare.op {
            ast::CompareOperator::Eq => self.code.emit(OpCode::Equal),
            ast::CompareOperator::Neq => self.code.emit(OpCode::NotEqual),
            ast::CompareOperator::Lt => self.code.emit(OpCode::Less),
            ast::CompareOperator::Lte => self.code.emit(OpCode::LessEqual),
            _ => {
                anyhow::bail!("Unexpected compare operator: {:?}", compare.op);
            }
        };

        Ok(())
    }

    fn logic(&mut self, logic: &ast::Logic) -> Result<()> {
        self.node(&logic.op1)?;
        self.node(&logic.op2)?;

        match logic.op {
            ast::LogicOperator::And => self.code.emit(OpCode::And),
            ast::LogicOperator::Or => self.code.emit(OpCode::Or),
        };

        Ok(())
    }

    fn not(&mut self, not: &ast::Not) -> Result<()> {
        self.node(&not.value)?;
        self.code.emit(OpCode::Not);

        Ok(())
    }

    fn literal_boolean(&mut self, literal_boolean: &ast::LiteralBoolean) -> Result<()> {
        let value = if literal_boolean.value { 1 } else { 0 };

        self.code.emit(OpCode::PushConstant {
            value: value.try_into()?,
        });

        Ok(())
    }

    fn if_(&mut self, if_: &ast::If) -> Result<()> {
        let mut end_jumps = Vec::new();

        for branch in if_.branches.iter() {
            if let Some(condition) = &branch.condition {
                // render if
                self.node(&condition)?;
                let if_jump = self.code.emit(OpCode::JumpIf { relative_offset: i24::ZERO });
                let else_jump = self.code.emit(OpCode::Jump { relative_offset: i24::ZERO });

                let offset = if_jump.compute_relative_offset(self.code.current_index());
                if_jump.update_jump_if(&mut self.code, offset)?;

                self.node(&branch.body)?;

                // go to endif
                let end_jump = self.code.emit(OpCode::Jump { relative_offset: i24::ZERO });
                end_jumps.push(end_jump);

                // else = end of block (will branch to else, or next elseif)
                let offset = else_jump.compute_relative_offset(self.code.current_index());
                else_jump.update_jump(&mut self.code, offset)?;
            } else {
                // else case, last one, only render body
                self.node(&branch.body)?;
            }
        }

        for end_jump in end_jumps {
            let offset = end_jump.compute_relative_offset(self.code.current_index());
            end_jump.update_jump(&mut self.code, offset)?;
        }

        Ok(())
    }

    fn loop_(&mut self, loop_: &ast::Loop) -> Result<()> {
        self.loop_manager_stack.begin_loop(&mut self.code);
        self.node(&loop_.body)?;
        self.loop_manager_stack.end_loop(&mut self.code)?;

        Ok(())
    }

    fn break_(&mut self, _break: &ast::Break) -> Result<()> {
        self.loop_manager_stack.emit_break(&mut self.code)
    }

    fn continue_(&mut self, _continue: &ast::Continue) -> Result<()> {
        self.loop_manager_stack.emit_continue(&mut self.code)
    }

    /// A statement, with the line it was written on noted on both sides of it:
    /// what a loop emits after its body belongs to the loop, not to the last
    /// line inside it.
    fn at_line(&mut self, at_line: &ast::AtLine) -> Result<()> {
        self.mark_line(at_line.line);
        self.node(&at_line.body)?;
        self.mark_line(at_line.line);

        Ok(())
    }

    fn mark_line(&mut self, line: u32) {
        let index = self.code.current_index();

        if let Some(last) = self.lines.last_mut() {
            // Nothing was emitted since the last mark, so this one replaces it.
            if last.0 == index {
                last.1 = line;
                return;
            }

            if last.1 == line {
                return;
            }
        }

        self.lines.push((index, line));
    }

    /// The body of one call, written out where it was called. Its 'return'
    /// lines are jumps to the end of it.
    fn inlined(&mut self, inlined: &ast::Inlined) -> Result<()> {
        let results = inlined
            .results
            .iter()
            .map(|name| self.variables.get_index(name))
            .collect::<Result<Vec<u8>>>()?;

        self.return_manager_stack.begin_call(results);
        self.node(&inlined.body)?;
        self.return_manager_stack.end_call(&mut self.code)
    }

    fn return_(&mut self, return_: &ast::Return) -> Result<()> {
        let results = self.return_manager_stack.results()?;

        if results.len() != return_.values.len() {
            anyhow::bail!(
                "A 'return' gives back {} values where {} were expected",
                return_.values.len(),
                results.len()
            );
        }

        for (value, index) in return_.values.iter().zip(results) {
            self.node(value)?;
            self.code.emit(OpCode::PopVariable { index });
        }

        self.return_manager_stack.emit_return(&mut self.code)
    }

    fn literal(&mut self, literal: &ast::Literal) -> Result<()> {
        self.code.emit(OpCode::PushConstant {
            value: literal.value.try_into()?,
        });

        Ok(())
    }

    fn arithmetic(&mut self, arithmetic: &ast::Arithmetic) -> Result<()> {
        self.node(&arithmetic.op1)?;
        self.node(&arithmetic.op2)?;

        match arithmetic.op {
            ast::ArithmeticOperator::Add => self.code.emit(OpCode::Add),
            ast::ArithmeticOperator::Sub => self.code.emit(OpCode::Sub),
            ast::ArithmeticOperator::Mul => self.code.emit(OpCode::Mul),
            ast::ArithmeticOperator::Div => self.code.emit(OpCode::Div),
            ast::ArithmeticOperator::Pow => self.code.emit(OpCode::Pow),
            ast::ArithmeticOperator::Mod => self.code.emit(OpCode::Mod),
        };

        Ok(())
    }

    fn rand(&mut self, rand: &ast::Rand) -> Result<()> {
        self.node(&rand.min)?;
        self.node(&rand.max)?;
        self.code.emit(OpCode::Rand);

        Ok(())
    }

    fn get_variable(&mut self, get_variable: &ast::GetVariable) -> Result<()> {
        self.code.emit(OpCode::PushVariable {
            index: self.variables.get_index(&get_variable.variable)?,
        });

        Ok(())
    }

    fn set_variable(&mut self, set_variable: &ast::SetVariable) -> Result<()> {
        self.node(&set_variable.value)?;
        self.code.emit(OpCode::PopVariable {
            index: self.variables.get_index(&set_variable.variable)?,
        });

        Ok(())
    }

    fn len(&mut self, _len: &ast::Len) -> Result<()> {
        self.code.emit(OpCode::Len);

        Ok(())
    }

    fn get(&mut self, get: &ast::Get) -> Result<()> {
        self.node(&get.index)?;

        match get.color {
            ast::GetColor::Red => self.code.emit(OpCode::GetRed),
            ast::GetColor::Green => self.code.emit(OpCode::GetGreen),
            ast::GetColor::Blue => self.code.emit(OpCode::GetBlue),
        };

        Ok(())
    }

    fn set(&mut self, set: &ast::Set) -> Result<()> {
        self.node(&set.index)?;
        self.node(&set.red)?;
        self.node(&set.green)?;
        self.node(&set.blue)?;
        self.code.emit(OpCode::Set);

        Ok(())
    }

    fn sleep(&mut self, sleep: &ast::Sleep) -> Result<()> {
        self.node(&sleep.delay)?;
        self.code.emit(OpCode::Sleep);

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::lang::parse;
    use crate::vm::{ExternalApi, VM};

    const LIGHTS: usize = 100;

    type Colors = Arc<Mutex<Vec<(u8, u8, u8)>>>;

    struct Strip {
        colors: Colors,
    }

    impl ExternalApi for Strip {
        /// The low end, so a program that reaches for a random number still
        /// gives the same answer every run.
        fn rand(&self, min: i32, _max: i32) -> i32 {
            min
        }

        fn len(&self) -> usize {
            LIGHTS
        }

        fn get(&self, index: usize) -> (u8, u8, u8) {
            self.colors.lock().unwrap()[index]
        }

        fn set(&self, index: usize, color: (u8, u8, u8)) {
            self.colors.lock().unwrap()[index] = color;
        }
    }

    /// Compiles the source and runs it on the real VM, which is the only way
    /// to see whether the jumps a written-out call makes land where they
    /// should. A program stops by running off its own end.
    fn run(source: &str) -> Vec<(u8, u8, u8)> {
        let program = parse(source).expect("the program should read cleanly");
        let text = compile_program(program).expect("the program should compile");
        let exec = Executable::from_text(&text).expect("the bytecode should load");

        let colors: Colors = Arc::new(Mutex::new(vec![(0, 0, 0); LIGHTS]));
        let mut vm = VM::new(Box::new(Strip {
            colors: colors.clone(),
        }));

        vm.load_executable(exec);

        while vm.running() {
            vm.tick();
        }

        let colors = colors.lock().unwrap();

        colors.clone()
    }

    /// Walks the program one instruction at a time and writes down each line
    /// as it is reached, which is what the stepper shows.
    fn step_through(source: &str) -> Vec<u32> {
        let program = parse(source).expect("the program should read cleanly");
        let stepping = compile_for_stepping(program).expect("the program should compile");
        let exec = Executable::from_text(&stepping.text).expect("the bytecode should load");

        let colors: Colors = Arc::new(Mutex::new(vec![(0, 0, 0); LIGHTS]));
        let mut vm = VM::new(Box::new(Strip { colors }));

        vm.load_executable(exec);

        let line_of = |index: usize| {
            stepping
                .lines
                .iter()
                .rev()
                .find(|(start, _)| *start <= index)
                .map(|(_, line)| *line)
        };

        let mut visited = Vec::new();
        let mut last = None;

        for _ in 0..10_000 {
            let Some(index) = vm.instruction_index() else {
                break;
            };

            let line = line_of(index);

            if line != last {
                if let Some(line) = line {
                    visited.push(line);
                }
                last = line;
            }

            vm.wake();

            if !vm.step() {
                break;
            }
        }

        visited
    }

    #[test]
    fn the_stepper_walks_the_lines_in_order() {
        let source = "\
x = 1
x = x + 1
set(0, x, 0, 0)
";

        assert_eq!(step_through(source), vec![1, 2, 3]);
    }

    #[test]
    fn the_stepper_goes_round_a_loop() {
        let source = "\
total = 0
for i in range(0, 2, 1):
    total = total + 1
set(0, total, 0, 0)
";

        let visited = step_through(source);

        assert_eq!(visited.first(), Some(&1));
        assert_eq!(visited.last(), Some(&4));
        assert_eq!(
            visited.iter().filter(|line| **line == 3).count(),
            2,
            "the body runs twice, so its line is reached twice: {:?}",
            visited
        );
        assert!(
            visited.iter().all(|line| (1..=4).contains(line)),
            "every line is one of the four written: {:?}",
            visited
        );
    }

    #[test]
    fn a_line_inside_a_function_is_the_line_it_was_written_on() {
        let source = "\
def double(n):
    return n * 2

set(0, double(3), 0, 0)
";

        let visited = step_through(source);

        assert!(
            visited.contains(&2),
            "stepping into the call reaches the return line: {:?}",
            visited
        );
        assert_eq!(visited.last(), Some(&4));
    }

    #[test]
    fn the_stepper_names_what_a_function_counts_with() {
        let source = "\
def wipe():
    for i in range(0, 3, 1):
        set(i, 0, 0, 0)
wipe()
wipe()
";

        let stepping = compile_for_stepping(parse(source).unwrap()).unwrap();
        let shown: Vec<&str> = stepping.variables.iter().map(|v| v.name.as_str()).collect();

        assert_eq!(shown, vec!["wipe.i", "wipe.i (2)"]);
    }

    #[test]
    fn a_function_hands_its_answer_back() {
        let lights = run("def double(n):\n    return n * 2\nset(0, double(3), 0, 0)\n");

        assert_eq!(lights[0], (6, 0, 0));
    }

    #[test]
    fn a_return_leaves_a_loop_as_well_as_the_function() {
        let source = "\
def first_match(limit):
    for i in range(0, limit, 1):
        if i == 3:
            return i
    return 0

set(0, first_match(10), 0, 0)
";

        assert_eq!(run(source)[0], (3, 0, 0));
    }

    #[test]
    fn every_call_starts_with_blank_names() {
        let source = "\
def count_up(n):
    total = 0
    for i in range(0, n, 1):
        total = total + 1
    return total

set(0, count_up(2), count_up(3), 0)
";

        assert_eq!(run(source)[0], (2, 3, 0));
    }

    #[test]
    fn a_call_can_sit_inside_another_call() {
        let source = "\
def double(n):
    return n * 2

def quadruple(n):
    return double(double(n))

set(0, quadruple(2), 0, 0)
";

        assert_eq!(run(source)[0], (8, 0, 0));
    }

    #[test]
    fn a_function_on_a_line_of_its_own_paints() {
        let source = "\
def dot(i):
    set(i, 1, 2, 3)

dot(5)
set(0, 9, 0, 0)
";

        let lights = run(source);

        assert_eq!(lights[5], (1, 2, 3));
        assert_eq!(lights[0], (9, 0, 0));
    }

    #[test]
    fn a_bare_return_leaves_the_function_early() {
        let source = "\
def paint(n):
    if n == 0:
        return
    set(n, 7, 7, 7)

paint(0)
paint(4)
set(0, 9, 0, 0)
";

        let lights = run(source);

        assert_eq!(lights[4], (7, 7, 7));
        assert_eq!(lights[0], (9, 0, 0));
    }

    #[test]
    fn several_values_come_back_at_once() {
        let source = "\
def pick(i):
    return i, i + 1, i + 2

r, g, b = pick(10)
set(0, r, g, b)
";

        assert_eq!(run(source)[0], (10, 11, 12));
    }

    #[test]
    fn a_call_inside_a_loop_starts_over_each_time() {
        let source = "\
def count_up(n):
    total = 0
    for step in range(0, n, 1):
        total = total + 1
    return total

for i in range(1, 4, 1):
    set(i, count_up(i), 0, 0)
";

        let lights = run(source);

        assert_eq!(lights[1], (1, 0, 0));
        assert_eq!(lights[2], (2, 0, 0));
        assert_eq!(lights[3], (3, 0, 0));
    }

    #[test]
    fn a_call_works_in_a_condition() {
        let source = "\
def double(n):
    return n * 2

i = 0
while double(i) < 6:
    set(i, 4, 0, 0)
    i = i + 1

set(9, 9, 0, 0)
";

        let lights = run(source);

        assert_eq!(lights[0], (4, 0, 0));
        assert_eq!(lights[2], (4, 0, 0));
        assert_eq!(lights[3], (0, 0, 0));
        assert_eq!(lights[9], (9, 0, 0));
    }

    #[test]
    fn a_function_reads_the_programs_own_variables() {
        let source = "\
brightness = 7

def dim(n):
    return n * brightness

set(0, dim(2), 0, 0)
";

        assert_eq!(run(source)[0], (14, 0, 0));
    }

    #[test]
    fn a_function_writes_the_programs_own_variables() {
        let source = "\
count = 0

def tick():
    count = count + 1

tick()
tick()
tick()
set(0, count, 0, 0)
";

        assert_eq!(run(source)[0], (3, 0, 0));
    }

    /// A name the program never sets belongs to the one call it is in, so two
    /// calls cannot see each other's.
    #[test]
    fn a_name_the_program_does_not_hold_stays_inside_the_function() {
        let source = "\
def bump(n):
    scratch = n + 1
    return scratch

set(0, bump(1), bump(5), 0)
";

        assert_eq!(run(source)[0], (2, 6, 0));
    }

    /// The walking light, which is what asked for all of this: a function
    /// that moves a variable of the program along.
    #[test]
    fn a_function_can_walk_a_light_along_the_strip() {
        let source = "\
last_index = 0

def next_light():
    set(last_index, 0, 0, 255)

    last_index = last_index + 1

    if last_index == len():
        last_index = 0

    set(last_index, 255, 255, 255)

repeat 3:
    next_light()
";

        let lights = run(source);

        assert_eq!(lights[0], (0, 0, 255));
        assert_eq!(lights[1], (0, 0, 255));
        assert_eq!(lights[2], (0, 0, 255));
        assert_eq!(lights[3], (255, 255, 255));
    }

    #[test]
    fn the_walking_light_comes_back_to_the_start() {
        let source = "\
last_index = 98

def next_light():
    set(last_index, 0, 0, 255)

    last_index = last_index + 1

    if last_index == len():
        last_index = 0

    set(last_index, 255, 255, 255)

repeat 2:
    next_light()
";

        let lights = run(source);

        assert_eq!(lights[98], (0, 0, 255));
        assert_eq!(lights[99], (0, 0, 255));
        assert_eq!(lights[0], (255, 255, 255));
    }
}
