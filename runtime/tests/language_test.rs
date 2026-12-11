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
