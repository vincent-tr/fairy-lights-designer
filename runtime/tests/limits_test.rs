//! The program has to fit in one ESPHome text entity value, 4096 characters.
//! Going over used to be silent: the device logs that the value is too long,
//! drops it and keeps running the previous program.

use runtime::{compile_ast, compile_program, parse};

/// Each sleep is two steps, a constant pushed and the call.
const STEPS_PER_SLEEP: usize = 2;
const MAX_STEPS: usize = 764;

fn sleeps(count: usize) -> String {
    "sleep(1)\n".repeat(count)
}

/// Same program, the route a blocks program takes.
fn as_blocks(source: &str) -> String {
    serde_json::to_string(&parse(source).expect("parses")).expect("serialises")
}

#[test]
fn a_program_that_exactly_fills_the_entity_is_accepted() {
    let source = sleeps(MAX_STEPS / STEPS_PER_SLEEP);

    let bytecode = compile_program(parse(&source).expect("parses")).expect("fits");

    // Pins the whole derivation against the real encoder: header, base64
    // padding and all. A change to any of them lands here.
    assert_eq!(bytecode.len(), 4096);
}

#[test]
fn one_step_too_many_is_refused() {
    let source = sleeps(MAX_STEPS / STEPS_PER_SLEEP + 1);

    let error = compile_program(parse(&source).expect("parses")).expect_err("does not fit");

    assert!(
        error.to_string().contains("too big for the lights"),
        "unhelpful message: {error}",
    );
    assert!(
        error.to_string().contains(&MAX_STEPS.to_string()),
        "the message should say the limit: {error}",
    );
}

#[test]
fn a_blocks_program_is_held_to_the_same_limit() {
    let fits = as_blocks(&sleeps(MAX_STEPS / STEPS_PER_SLEEP));
    let over = as_blocks(&sleeps(MAX_STEPS / STEPS_PER_SLEEP + 1));

    assert_eq!(compile_ast(&fits).expect("fits").len(), 4096);

    let error = compile_ast(&over).expect_err("does not fit");
    assert!(
        error.to_string().contains("too big for the lights"),
        "unhelpful message: {error}",
    );
}
