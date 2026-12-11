// Renders every stored blocks program to both the AST the compiler consumes and
// the textual language, so the parser can be checked against her real work.
//
//   node ui/tools/export-corpus.mjs <http://host:port | programs.json> [outdir]
//
// A programs.json is the array that bsondump produces from a mongo dump.

import { mkdir, readFile, writeFile, rm } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import * as Blockly from 'blockly';

import blocks from '../blocks.js';
import { generator } from '../generator.js';
import { codeGenerator } from '../code-generator.js';
import coverage from './coverage-program.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const DEFAULT_OUT = resolve(HERE, '../../runtime/tests/corpus');

const [source, outArg] = process.argv.slice(2);

if (!source) {
  console.error('usage: export-corpus.mjs <http://host:port | programs.json> [outdir]');
  process.exit(2);
}

const out = outArg ? resolve(outArg) : DEFAULT_OUT;

// The coverage program rides along with every export: it is the only fixture
// that reaches the constructs her own programs never use.
const programs = [
  ...coverage,
  ...(source.startsWith('http') ? await fromApi(source) : await fromFile(source)),
];

Blockly.Blocks['math_change'] = null;
Blockly.defineBlocksWithJsonArray(blocks);

await rm(out, { recursive: true, force: true });
await mkdir(out, { recursive: true });

let exported = 0;
const skipped = [];
const failed = [];

for (const program of programs) {
  if (program.kind === 'code') {
    skipped.push(`${program.name} (already code)`);
    continue;
  }

  try {
    const { ast, code } = render(program.content);
    const slug = slugify(program.name);

    await writeFile(`${out}/${slug}.ast.json`, JSON.stringify(ast, null, 2) + '\n');
    await writeFile(`${out}/${slug}.code.txt`, code);

    exported += 1;
    console.log(`  ${slug}  ${code.split('\n').length - 1} lines, ${ast.variables.length} variables`);
  } catch (error) {
    failed.push(`${program.name}: ${error.message}`);
  }
}

console.log(`\nexported ${exported} to ${out}`);
for (const entry of skipped) {
  console.log(`skipped  ${entry}`);
}
for (const entry of failed) {
  console.log(`FAILED   ${entry}`);
}

process.exit(failed.length ? 1 : 0);

function render(content) {
  const workspace = new Blockly.Workspace();

  try {
    Blockly.serialization.workspaces.load(content, workspace);

    const tops = workspace.getTopBlocks(true);
    if (tops.length !== 1) {
      throw new Error(`expected 1 top block, found ${tops.length}`);
    }

    const variables = Blockly.Variables.allUsedVarModels(workspace).map(variable => variable.name);
    const body = JSON.parse(generator.workspaceToCode(workspace));
    const code = codeGenerator.workspaceToCode(workspace);

    return { ast: { variables, body }, code };
  } finally {
    workspace.dispose();
  }
}

async function fromApi(base) {
  const list = await getJson(`${base}/api/list`);

  const programs = [];
  for (const item of list) {
    const program = await getJson(`${base}/api/read/${item.id}`);
    programs.push(program);
  }

  return programs;
}

async function getJson(url) {
  const response = await fetch(url);
  if (!response.ok) {
    throw new Error(`${url}: ${response.status}`);
  }

  return await response.json();
}

async function fromFile(path) {
  const text = await readFile(path, 'utf8');

  // Either a JSON array, or one JSON document per line as bsondump writes it.
  const trimmed = text.trimStart();
  if (trimmed.startsWith('[')) {
    return plainJson(JSON.parse(trimmed));
  }

  return text.split('\n').filter(line => line.trim()).map(line => JSON.parse(line)).map(plainJson);
}

// bsondump writes Extended JSON, where an integer is {"$numberLong": "100"}.
// Left as is, every number in a workspace loads as 0.
function plainJson(node) {
  if (Array.isArray(node)) {
    return node.map(plainJson);
  }

  if (node === null || typeof node !== 'object') {
    return node;
  }

  const keys = Object.keys(node);
  if (keys.length === 1) {
    const [key] = keys;

    if (key === '$numberLong' || key === '$numberInt' || key === '$numberDouble') {
      return Number(node[key]);
    }

    if (key === '$oid') {
      return node[key];
    }
  }

  return Object.fromEntries(keys.map(key => [key, plainJson(node[key])]));
}

function slugify(name) {
  return name
    .normalize('NFD')
    .replace(/[̀-ͯ]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-|-$/g, '');
}
