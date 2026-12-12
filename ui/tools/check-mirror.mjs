// Checks that the block mirror draws what it was given.
//
//   node ui/tools/check-mirror.mjs [corpus-dir]
//
// Every fixture in the corpus came out of the block editor, so turning its
// AST back into blocks and reading those blocks again has to give the same
// AST. Anything else means the picture does not mean the program.

import { readdir, readFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import * as Blockly from 'blockly';

import blocks from '../blocks.js';
import { generator } from '../generator.js';
import { blocksFromProgram } from '../block-mirror.js';

const HERE = dirname(fileURLToPath(import.meta.url));
const corpus = resolve(process.argv[2] || resolve(HERE, '../../runtime/tests/corpus'));

Blockly.Blocks['math_change'] = null;
Blockly.defineBlocksWithJsonArray(blocks);

const names = (await readdir(corpus)).filter(name => name.endsWith('.ast.json')).sort();

let failed = 0;

for (const name of names) {
  const expected = JSON.parse(await readFile(`${corpus}/${name}`, 'utf8'));
  const slug = name.replace('.ast.json', '');

  const drawn = blocksFromProgram(expected);

  if (drawn.reason) {
    console.log(`FAIL ${slug}: refused, ${drawn.reason}`);
    failed += 1;
    continue;
  }

  let actual;
  const workspace = new Blockly.Workspace();

  try {
    Blockly.serialization.workspaces.load(drawn.workspace, workspace);

    const tops = workspace.getTopBlocks(true);
    if (tops.length !== 1) {
      throw new Error(`drew ${tops.length} top blocks`);
    }

    actual = {
      variables: Blockly.Variables.allUsedVarModels(workspace).map(variable => variable.name),
      body: JSON.parse(generator.workspaceToCode(workspace)),
    };
  } catch (error) {
    console.log(`FAIL ${slug}: ${error.message}`);
    failed += 1;
    continue;
  } finally {
    workspace.dispose();
  }

  const same = JSON.stringify(sorted(actual)) === JSON.stringify(sorted(expected));

  if (same) {
    console.log(`ok   ${slug}`);
  } else {
    console.log(`FAIL ${slug}: the blocks read back as a different program`);
    failed += 1;
  }
}

// Blockly numbers variables by the order it meets them, which the mirror has
// no way to reproduce, so the two lists are compared as sets.
function sorted(program) {
  return { variables: [...program.variables].sort(), body: program.body };
}

console.log(failed ? `\n${failed} of ${names.length} failed` : `\nall ${names.length} drawn and read back alike`);

process.exit(failed ? 1 : 0);
