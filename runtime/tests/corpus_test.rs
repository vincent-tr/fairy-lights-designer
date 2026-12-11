//! Differential test over the programs written in the block editor.
//!
//! Each fixture pair is one of her programs in two forms: the AST the block
//! editor produces, and the same program rendered in the textual language.
//! Both must compile to the same bytecode, which makes her own work the
//! oracle for the parser rather than examples invented here.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use runtime::{compile_ast, compile_program, parse, Program};

#[test]
fn text_and_blocks_compile_alike() {
    let mut checked = 0;

    for code_path in fixtures() {
        let slug = code_path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".code.txt"))
            .expect("fixtures() only yields .code.txt paths")
            .to_owned();

        let ast_path = code_path.with_file_name(format!("{slug}.ast.json"));
        let source = read(&code_path);
        let ast_json = read(&ast_path);

        let parsed = match parse(&source) {
            Ok(program) => program,
            Err(diagnostic) => panic!("{slug}: the text did not parse: {diagnostic}"),
        };

        let from_blocks: Program =
            serde_json::from_str(&ast_json).unwrap_or_else(|e| panic!("{slug}: bad fixture: {e}"));

        assert_eq!(
            names(&parsed.variables),
            names(&from_blocks.variables),
            "{slug}: the text and the blocks do not use the same variables",
        );

        // Blockly numbers variables in the order they were created, which the
        // text cannot record. Only the set has to agree; the order is the
        // block editor's, so take it from there before comparing bytecode.
        let from_text = Program {
            variables: from_blocks.variables.clone(),
            body: parsed.body,
        };

        let expected = compile_ast(&ast_json)
            .unwrap_or_else(|e| panic!("{slug}: the blocks program did not compile: {e}"));
        let actual = compile_program(from_text)
            .unwrap_or_else(|e| panic!("{slug}: the text program did not compile: {e}"));

        assert_eq!(actual, expected, "{slug}: the two forms differ");

        checked += 1;
    }

    assert!(checked > 0, "no fixtures found in {}", corpus().display());
}

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus")
}

fn fixtures() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(corpus())
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", corpus().display()))
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| path.to_string_lossy().ends_with(".code.txt"))
        .collect();

    paths.sort();
    paths
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

fn names(variables: &[String]) -> BTreeSet<&str> {
    variables.iter().map(String::as_str).collect()
}
