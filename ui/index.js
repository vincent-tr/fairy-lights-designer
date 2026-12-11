import * as wasm from '../runtime/pkg/runtime.js';

import * as Blockly from 'blockly';

import toolbox from './toolbox.js';
import blocks from './blocks.js';
import { generator } from './generator.js';
import { codeGenerator } from './code-generator.js';
import * as api from './api.js';

const KIND_BLOCKS = 'blocks';
const KIND_CODE = 'code';

// Markers for the program list. Blocks is a Blockly loop seen edge on, code is
// an assignment with the colours an editor would give it.
const ICONS = {
  [KIND_BLOCKS]:
    '<svg class="kind-icon" viewBox="0 0 22 16" aria-hidden="true">'
    + '<rect x="4" y="2" width="4.5" height="12" rx="1" fill="#378ADD"/>'
    + '<rect x="9.5" y="2" width="8.5" height="7" rx="1" fill="#97C459"/>'
    + '<rect x="9.5" y="10" width="8.5" height="4" rx="1" fill="#D85A30"/>'
    + '</svg>',
  [KIND_CODE]:
    '<svg class="kind-icon" viewBox="0 0 22 16" aria-hidden="true">'
    + '<text x="1" y="12" fill="#378ADD">i</text>'
    + '<text x="6" y="12" fill="#888780">=</text>'
    + '<text x="14" y="12" fill="#EF9F27">3</text>'
    + '</svg>',
};

let blocklyLoading = false;
let workspace = null;
let currentId = null;
let currentKind = KIND_BLOCKS;
let items = [];

window.fairy_api = api;

setupWasm();
setupBlockly();
setupCode();
setupManagement();

function setupWasm() {

  const WIDTH = 1000;
  const HEIGHT = 1000;
  
  const canvas = document.getElementById("render");
  const ctx = canvas.getContext("2d");

  const renderRunning = document.getElementById("render-running");

  wasm.init();
  
  requestAnimationFrame(render);
  
  function render() {
    const data = wasm.render();
    const imageData = new ImageData(data, WIDTH, HEIGHT);
    ctx.putImageData(imageData, 0, 0);

    const running = wasm.running();
    renderRunning.style.visibility = running ? "visible" : "hidden";

    requestAnimationFrame(render);
  }
}

function setupBlockly() {
  // Disable 'set variable to'
  Blockly.Blocks['math_change'] = null;

  Blockly.defineBlocksWithJsonArray(blocks);
  workspace = Blockly.inject('blockly', { toolbox });

  workspace.addChangeListener((event) => {
    if (event.type === Blockly.Events.FINISHED_LOADING) {
      blocklyLoading = false;
      return;
    }

    if (!event.isUiEvent && !blocklyLoading && currentKind === KIND_BLOCKS) {
      onUpdate();
    }
  });

  const runButton = document.getElementById('run');
  const copyButton = document.getElementById('copy');
  const textbox = document.getElementById('bytecode');

  runButton.addEventListener('click', () => {
    run();
  });

  copyButton.addEventListener('click', () => {
    navigator.clipboard.writeText(textbox.value);
  });

  document.getElementById('show-code').addEventListener('click', onShowCode);
  document.getElementById('convert-code').addEventListener('click', onConvertToCode);
}

// The blocks program rendered in the textual language, same program, other form.
function generateCode() {
  checkSingleTopBlock();

  return codeGenerator.workspaceToCode(workspace);
}

function onShowCode() {
  if (currentKind !== KIND_BLOCKS) {
    return;
  }

  const preview = document.getElementById('code-preview');

  try {
    preview.value = generateCode();
  } catch (error) {
    preview.value = String(error.message || error);
  }

  document.getElementById('code-dialog').showModal();
}

function onConvertToCode() {
  if (currentKind !== KIND_BLOCKS) {
    return;
  }

  const name = document.getElementById('name').value + ' (code)';

  runAsync(async () => {
    const content = generateCode();

    const id = await api.create(name, KIND_CODE, content);
    await refreshList();
    await setCurrent(id);
  });
}

function setupCode() {
  const source = document.getElementById('code-source');
  let timer = null;

  // Saved a second after she stops typing, so a lost tab costs at most that.
  // The target is captured now: switching program before it fires must not
  // write this text into the program she just opened.
  source.addEventListener('input', () => {
    const id = currentId;
    const kind = currentKind;
    const name = document.getElementById('name').value;
    const content = source.value;

    clearTimeout(timer);
    timer = setTimeout(() => save(id, kind, name, content), 1000);
  });
}

function checkSingleTopBlock() {
  const tops = workspace.getTopBlocks(true);
  if (tops.length !== 1) {
    throw new Error('Only one top block allowed');
  }
}

function run() {
  if (currentKind !== KIND_BLOCKS) {
    return;
  }

  Blockly.Variables.allUsedVarModels(workspace).forEach(variable => {
    console.log("variable: ", variable.getId(), variable.name);
  });

  checkSingleTopBlock();

  const variables = Blockly.Variables.allUsedVarModels(workspace).map(variable => variable.name);
  const body = JSON.parse(generator.workspaceToCode(workspace));
  const ast = { variables, body };

  console.log('AST', ast);

  const bytecode = wasm.compile(JSON.stringify(ast));

  const textbox = document.getElementById('bytecode');
  textbox.value = bytecode;

  console.log('Bytecode', bytecode);

  wasm.execute(bytecode);
}

function setupManagement() {
  const listButton = document.getElementById('list-button');
  listButton.addEventListener('click', (event) => {
    event.stopPropagation();
    toggleList();
  });

  // A click anywhere else, or Escape, puts the list away.
  document.getElementById('list-popup').addEventListener('click', (event) => {
    event.stopPropagation();
  });

  document.addEventListener('click', closeList);
  document.addEventListener('keydown', (event) => {
    if (event.key === 'Escape') {
      closeList();
    }
  });

  const newButton = document.getElementById('new');
  newButton.addEventListener('click', onNew);

  const deleteButton = document.getElementById('delete');
  deleteButton.addEventListener('click', onDelete);

  const duplicateButton = document.getElementById('duplicate');
  duplicateButton.addEventListener('click', onDuplicate);

  const name = document.getElementById('name');
  name.addEventListener('change', onUpdate);

  runAsync(async () => {
    await refreshList();
    if (items.length) {
      await setCurrent(items[0].id);
    }
  });
}

function toggleList() {
  if (document.getElementById('list-popup').hidden) {
    openList();
    return;
  }

  closeList();
}

function openList() {
  document.getElementById('list-popup').hidden = false;
  document.getElementById('list-button').setAttribute('aria-expanded', 'true');
}

function closeList() {
  document.getElementById('list-popup').hidden = true;
  document.getElementById('list-button').setAttribute('aria-expanded', 'false');
}

function iconFor(kind) {
  return ICONS[kind] || ICONS[KIND_BLOCKS];
}

function renderList() {
  const popup = document.getElementById('list-popup');
  popup.replaceChildren(...items.map(buildRow));

  const item = items.find(entry => entry.id === currentId);

  // The icon markup is ours; the name is hers, so it goes in as text.
  document.getElementById('list-button-icon').innerHTML = item ? iconFor(item.kind) : '';
  document.getElementById('list-button-name').textContent = item ? item.name : '';
}

function buildRow(item) {
  const row = document.createElement('li');
  row.className = 'list-row';
  row.setAttribute('role', 'option');
  row.setAttribute('aria-selected', item.id === currentId ? 'true' : 'false');

  const icon = document.createElement('span');
  icon.innerHTML = iconFor(item.kind);

  const label = document.createElement('span');
  label.textContent = item.name;

  row.append(icon, label);

  row.addEventListener('click', () => {
    closeList();

    if (item.id !== currentId) {
      runAsync(() => setCurrent(item.id));
    }
  });

  return row;
}

function onNew() {
  runAsync(async () => {
    const kind = await askKind();
    if (!kind) {
      return;
    }

    const name = 'New program';
    const content = kind === KIND_CODE ? '' : {};

    const id = await api.create(name, kind, content);
    await refreshList();
    await setCurrent(id);
  });
}

function askKind() {
  const dialog = document.getElementById('new-dialog');

  return new Promise(resolve => {
    dialog.returnValue = '';
    dialog.addEventListener('close', () => resolve(dialog.returnValue || null), { once: true });
    dialog.showModal();
  });
}

function onUpdate() {
  const kind = currentKind;

  save(currentId, kind, document.getElementById('name').value, readEditor(kind));
}

function save(id, kind, name, content) {
  if (!id) {
    return;
  }

  const item = items.find(entry => entry.id === id);
  if (item) {
    item.name = name;
    item.kind = kind;
    renderList();
  }

  runAsync(async () => {
    await api.update(id, name, kind, content);
  });
}

function onDelete() {
  const id = currentId;
  const name = document.getElementById('name').value;

  if (!confirm(`Are you sure you want to delete this program?\n\n  ${name}`)) {
    return;
  }

  runAsync(async () => {
    await api.remove(id);
    currentId = null;

    await refreshList();

    if (items.length) {
      await setCurrent(items[0].id);
      return;
    }

    document.getElementById('name').value = '';
  });
}

function onDuplicate() {
  const kind = currentKind;
  const name = document.getElementById('name').value + ' (copy)';
  const content = readEditor(kind);

  runAsync(async () => {
    const id = await api.create(name, kind, content);
    await refreshList();
    await setCurrent(id);
  });
}

function readEditor(kind) {
  if (kind === KIND_CODE) {
    return document.getElementById('code-source').value;
  }

  return Blockly.serialization.workspaces.save(workspace);
}

async function setCurrent(id) {
  wasm.reset();
  const textbox = document.getElementById('bytecode');
  textbox.value = "";

  const item = await api.read(id);

  currentId = id;
  currentKind = item.kind;

  renderList();

  const name = document.getElementById('name');
  name.value = item.name;

  showEditor(item.kind);

  if (item.kind === KIND_CODE) {
    const source = document.getElementById('code-source');
    source.value = typeof item.content === 'string' ? item.content : '';
    return;
  }

  blocklyLoading = true;
  try {
    Blockly.serialization.workspaces.load(item.content, workspace);
  } catch (error) {
    blocklyLoading = false;
    throw error;
  }
}

function showEditor(kind) {
  const isCode = kind === KIND_CODE;

  document.getElementById('blockly').style.display = isCode ? 'none' : '';
  document.getElementById('code').style.display = isCode ? 'flex' : 'none';

  // The parser lands in a later step, so a code program has nothing to run yet.
  document.getElementById('run').disabled = isCode;

  // Both act on the block workspace, so they are meaningless on a code program.
  document.getElementById('show-code').disabled = isCode;
  document.getElementById('convert-code').disabled = isCode;

  if (isCode) {
    workspace.clear();
    return;
  }

  Blockly.svgResize(workspace);
}

async function refreshList() {
  items = await api.list();
  renderList();
}

function runAsync(target) {
  target().catch(error => {
    console.error(error);
  });
}
