//! What the corpus cannot pin down: the shape of expressions the block editor
//! never produces, and the messages a mistake gets back.

use runtime::parse;

/// The AST, flattened to one line, so a test can state the shape it wants.
fn shape(source: &str) -> String {
    let program = parse(source).unwrap_or_else(|d| panic!("{source:?} did not parse: {d}"));

    format!("{program}")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn error(source: &str) -> runtime::Diagnostic {
    parse(source).expect_err(&format!("{source:?} parsed but should not have"))
}

#[test]
fn minus_and_power_bind_as_they_do_in_python() {
    // -2 ** 2 is -(2 ** 2), so the minus cannot have been folded into the base.
    assert_eq!(
        shape("x = -2 ** 2\n"),
        "Program Variable(x) SetVariable(variable=x, value=Sub(op1=Literal(0), \
         op2=Pow(op1=Literal(2), op2=Literal(2))))",
    );

    // 2 ** -2 keeps the minus on the exponent, where it is one literal.
    assert_eq!(
        shape("x = 2 ** -2\n"),
        "Program Variable(x) SetVariable(variable=x, value=Pow(op1=Literal(2), op2=Literal(-2)))",
    );

    // '**' is right associative.
    assert_eq!(
        shape("x = 2 ** 3 ** 2\n"),
        "Program Variable(x) SetVariable(variable=x, value=Pow(op1=Literal(2), \
         op2=Pow(op1=Literal(3), op2=Literal(2))))",
    );
}

#[test]
fn a_lone_minus_sign_makes_one_negative_literal() {
    assert_eq!(
        shape("x = -5\n"),
        "Program Variable(x) SetVariable(variable=x, value=Literal(-5))",
    );
}

#[test]
fn not_binds_looser_than_a_comparison() {
    assert_eq!(
        shape("x = 1\nif not x < 3:\n    sleep(1)\n"),
        "Program Variable(x) SetVariable(variable=x, value=Literal(1)) \
         If(condition=Not(value=Lt(op1=GetVariable(variable=x), op2=Literal(3)))) Sleep(delay=Literal(1))",
    );
}

#[test]
fn and_binds_tighter_than_or() {
    assert_eq!(
        shape("if True or True and False:\n    sleep(1)\n"),
        "Program If(condition=Or(op1=LiteralBoolean(true), \
         op2=And(op1=LiteralBoolean(true), op2=LiteralBoolean(false)))) Sleep(delay=Literal(1))",
    );
}

#[test]
fn variables_come_out_in_the_order_they_first_appear() {
    let program = parse("b = 1\na = b\nc = a\n").expect("parses");

    assert_eq!(program.variables, vec!["b", "a", "c"]);
}

#[test]
fn a_chain_of_comparisons_is_refused() {
    let diagnostic = error("if 1 < 2 < 3:\n    sleep(1)\n");

    assert_eq!(diagnostic.message, "two comparisons in a row");
    assert_eq!(diagnostic.hint.as_deref(), Some("join them with 'and', as in 'a < b and b < c'"));
    assert_eq!((diagnostic.line, diagnostic.column), (1, 10));
}

#[test]
fn a_tab_is_refused_with_a_way_out() {
    let diagnostic = error("while True:\n\tsleep(1)\n");

    assert_eq!(diagnostic.line, 2);
    assert!(diagnostic.hint.is_some(), "a tab should say what to do instead");
}

#[test]
fn a_block_with_nothing_in_it_is_refused() {
    let diagnostic = error("while True:\nsleep(1)\n");

    assert_eq!(diagnostic.message, "this block is empty");
}

#[test]
fn a_builtin_name_cannot_become_a_variable() {
    assert_eq!(
        error("len = 3\n").message,
        "'len' is the name of a built in action",
    );
    assert_eq!(
        error("for set in range(0, 3, 1):\n    sleep(1)\n").message,
        "'set' is the name of a built in action",
    );
}

#[test]
fn an_action_that_gives_nothing_back_cannot_be_used_as_a_value() {
    let diagnostic = error("x = sleep(1)\n");

    assert_eq!(diagnostic.message, "'sleep' does not give back a value");
    assert_eq!(diagnostic.hint.as_deref(), Some("put it on a line of its own"));
}

#[test]
fn range_outside_a_for_line_says_where_it_belongs() {
    let diagnostic = error("x = range(0, 3, 1)\n");

    assert_eq!(diagnostic.message, "'range' only belongs in a 'for' line");
}

#[test]
fn an_unexpected_indent_is_named_as_one() {
    let diagnostic = error("    sleep(1)\n");

    assert_eq!(diagnostic.line, 1);
    assert!(
        diagnostic.message.contains("indented"),
        "unhelpful message: {}",
        diagnostic.message,
    );
}

#[test]
fn an_empty_program_is_refused() {
    assert_eq!(error("\n# nothing but a comment\n").message, "this program is empty");
}

#[test]
fn comments_and_blank_lines_do_not_break_a_block() {
    assert_eq!(
        shape("while True:\n    # keep going\n\n    sleep(1)\n"),
        "Program While(condition=LiteralBoolean(true)) Sleep(delay=Literal(1))",
    );
}

// --- functions ---

#[test]
fn a_function_reads_as_a_definition_and_a_call() {
    assert_eq!(
        shape("def double(n):\n    return n * 2\nx = double(3)\n"),
        "Program Variable(x) Def(name=double, parameters=n) \
         Return(Mul(op1=GetVariable(variable=n), op2=Literal(2))) \
         SetVariable(variable=x, value=Call(name=double, Literal(3)))",
    );
}

#[test]
fn a_function_body_keeps_its_names_to_itself() {
    // 'n' belongs to the function, so it is not one of the program's own.
    let program = parse("def twice(n):\n    return n + n\nx = twice(1)\n").expect("should parse");

    assert_eq!(program.variables, vec!["x"]);
}

#[test]
fn a_function_reaches_a_variable_of_the_program() {
    // 'brightness' is set below the function, which still counts.
    let source = "def dim(n):\n    return n * brightness\nbrightness = 10\nx = dim(1)\n";

    assert!(parse(source).is_ok(), "a function should see the program's variables");
}

#[test]
fn a_name_set_nowhere_is_refused() {
    let diagnostic = error("def dim(n):\n    return n * brightness\nx = dim(1)\n");

    assert_eq!(
        diagnostic.message,
        "nothing called 'brightness' is ever set in this program"
    );
    assert_eq!(
        diagnostic.hint.as_deref(),
        Some("set it above, or pass it in between the brackets")
    );
    assert_eq!(diagnostic.line, 2);
}

#[test]
fn a_name_only_a_function_sets_is_not_a_variable_of_the_program() {
    let program =
        parse("def bump(n):\n    scratch = n + 1\n    return scratch\nx = bump(1)\n").expect("should parse");

    assert_eq!(program.variables, vec!["x"]);
}

#[test]
fn return_outside_a_function_is_refused() {
    let diagnostic = error("return 3\n");

    assert_eq!(diagnostic.message, "'return' only works inside a function");
}

#[test]
fn a_function_that_calls_itself_is_refused() {
    let diagnostic = error("def down(n):\n    return down(n - 1)\nx = down(3)\n");

    assert_eq!(diagnostic.message, "'down' ends up calling itself");
    assert_eq!(diagnostic.line, 2);
}

#[test]
fn a_circle_of_calls_is_refused() {
    let source = "\
def one(n):
    return two(n)

def two(n):
    return one(n)

x = one(1)
";

    assert_eq!(error(source).message, "'one' ends up calling itself");
}

#[test]
fn calling_a_function_that_is_not_there_says_so() {
    let diagnostic = error("x = sparkle(1)\n");

    assert_eq!(diagnostic.message, "there is no function called 'sparkle'");
    assert_eq!(
        diagnostic.hint.as_deref(),
        Some("write 'def sparkle(...):' above, or check the spelling")
    );
}

#[test]
fn the_wrong_number_of_arguments_says_how_many_are_wanted() {
    let diagnostic = error("def pair(a, b):\n    return a + b\nx = pair(1)\n");

    assert_eq!(diagnostic.message, "'pair' wants 2 things, and this line gives it 1 thing");
    assert_eq!(diagnostic.hint.as_deref(), Some("it was written as 'def pair(a, b)'"));
}

#[test]
fn a_function_that_gives_nothing_back_cannot_be_used_as_a_value() {
    let diagnostic = error("def dot(i):\n    set(i, 1, 1, 1)\nx = dot(1)\n");

    assert_eq!(diagnostic.message, "'dot' does not give anything back");
    assert_eq!(
        diagnostic.hint.as_deref(),
        Some("put a 'return' in it, or call it on a line of its own")
    );
}

#[test]
fn a_function_that_only_sometimes_returns_cannot_be_used_as_a_value() {
    let source = "\
def maybe(n):
    if n > 0:
        return 1

x = maybe(2)
";

    let diagnostic = error(source);

    assert_eq!(diagnostic.message, "'maybe' does not always give something back");
    assert_eq!(diagnostic.hint.as_deref(), Some("add a 'return' at the end of it"));
}

#[test]
fn an_if_with_an_else_counts_as_always_returning() {
    let source = "\
def sign(n):
    if n > 0:
        return 1
    else:
        return 0

x = sign(2)
";

    assert!(parse(source).is_ok(), "both ways out return, so this should be allowed");
}

#[test]
fn returns_that_disagree_are_refused() {
    let source = "\
def muddle(n):
    if n > 0:
        return 1, 2
    return 3

x = muddle(1)
";

    let diagnostic = error(source);

    assert_eq!(
        diagnostic.message,
        "this 'return' gives back one value, another one gives back 2 values"
    );
}

#[test]
fn the_names_on_the_left_have_to_match_what_comes_back() {
    let source = "\
def pair(i):
    return i, i + 1

a, b, c = pair(1)
";

    let diagnostic = error(source);

    assert_eq!(diagnostic.message, "'pair' gives back 2 values, and this line wants 3 values");
}

#[test]
fn only_a_function_can_feed_several_names() {
    let diagnostic = error("a, b = 1 + 2\n");

    assert_eq!(diagnostic.message, "only a function gives back several things at once");
}

#[test]
fn a_function_inside_a_function_is_refused() {
    let diagnostic = error("def outer(n):\n    def inner(m):\n        return m\n    return n\nx = outer(1)\n");

    assert_eq!(diagnostic.message, "a function cannot be written inside another one");
}

#[test]
fn break_outside_a_loop_is_refused() {
    let diagnostic = error("x = 1\nbreak\n");

    assert_eq!(diagnostic.message, "'break' only works inside a loop");
    assert_eq!(
        diagnostic.hint.as_deref(),
        Some("put it inside a 'while', 'until', 'repeat' or 'for'")
    );
}

#[test]
fn a_break_cannot_reach_out_of_a_function_into_the_caller() {
    let source = "\
def stop():
    break

while True:
    stop()
";

    assert_eq!(error(source).message, "'break' only works inside a loop");
}

#[test]
fn a_program_of_nothing_but_functions_is_refused() {
    let diagnostic = error("def double(n):\n    return n * 2\n");

    assert_eq!(
        diagnostic.message,
        "this program only holds functions, so it does nothing"
    );
}
