# fairy-lights-designer

## Setup environment

```bash
rustup update
rustup target add wasm32-unknown-unknown
curl https://rustwasm.github.io/wasm-pack/installer/init.sh -sSf | sh
```

## Release

- bump DOCKER_PACKAGE_VERSION in Makefile
- `make docker-publish`

## Notes

- Storage: `programs` collection, one `{ _id, name, kind, content }` document per program.
  - `kind = blocks`: `content` is a Blockly workspace (object).
  - `kind = code`: `content` is the program source (string).

- Interpreter:
  - Interpreter: https://github.com/hashemi/cloxpp

```
The program must be infinite, with loops and sleep

Opcodes of 8 bits + 24 bits of argument

4 functions:
- sleep(ms)
- (r, g, b) = get(index)
- set(index, r, g, b)
- res = len() // length of the light string

Local variables of type i32
(As many as wanted, initialized to 0, the compiler maps name => index, and the runtime allocates new indices on the fly)

If/loop/break/continue
=> Label, conditional jumps on 0 or on !0, unconditional jumps
+ - * / %
Literals (i24 ?)
Op < > != == ! which fills an i32 with 1 or 0
```

- Blockly:
  - Blockly custom generator: https://github.com/google/blockly-samples/tree/master/codelabs/custom_generator
  - Blockly example: https://github.com/jaelle/blockly-page-editor/blob/gh-pages/blockly.html
  - Blockly developer tools: https://google.github.io/blockly-samples/examples/developer-tools/index.html

- Wasm:
  - Rust wasm: https://rustwasm.github.io/wasm-bindgen/examples/julia.html
  - Wasm engine: https://rustwasm.github.io/docs/book/game-of-life/implementing.html
