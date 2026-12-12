import * as wasm from '../runtime/pkg/runtime.js';

import * as Blockly from 'blockly';

import toolbox from './toolbox.js';
import blocks from './blocks.js';
import { generator } from './generator.js';
import { codeGenerator } from './code-generator.js';
import { createCodeEditor } from './code-editor.js';
import { blocksFromProgram } from './block-mirror.js';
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
let codeEditor = null;
let workspace = null;
let mirror = null;
let playing = null;
let lastValues = new Map();
let currentId = null;
let currentKind = KIND_BLOCKS;
let items = [];

window.fairy_api = api;

setupWasm();
setupBlockly();
setupCode();
setupStepper();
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

// The same blocks, read only. Nothing here is ever saved: the text is the
// program and this is a picture of it. Built on first use, because Blockly
// cannot measure itself inside a pane that is still hidden.
function mirrorWorkspace() {
  if (!mirror) {
    mirror = Blockly.inject('mirror-blocks', {
      readOnly: true,
      trashcan: false,
      scrollbars: true,
      zoom: { controls: true, wheel: true, startScale: 0.7 },
    });
  }

  return mirror;
}

// Redrawn a moment after she stops typing. While the text does not read, the
// last picture stays up rather than flickering away at every half-typed word.
function updateMirror() {
  if (currentKind !== KIND_CODE) {
    return;
  }

  const reason = document.getElementById('mirror-reason');

  let drawn;
  try {
    drawn = blocksFromProgram(JSON.parse(wasm.parse_source(codeEditor.getValue())));
  } catch (error) {
    // Half typed. The editor already underlines why, so the picture waits.
    return;
  }

  if (drawn.reason) {
    mirrorWorkspace().clear();
    reason.textContent = `No picture: ${drawn.reason}.`;
    reason.hidden = false;
    return;
  }

  reason.hidden = true;
  Blockly.serialization.workspaces.load(drawn.workspace, mirrorWorkspace());
  Blockly.svgResize(mirrorWorkspace());
}

function setupCode() {
  let timer = null;
  let drawing = null;

  codeEditor = createCodeEditor({
    parent: document.getElementById('code-source'),

    // The editor underlines what this returns, so it reads the parser direct.
    diagnose: source => {
      const reported = wasm.diagnose_source(source);

      return reported ? JSON.parse(reported) : null;
    },

    // Saved a second after she stops typing, so a lost tab costs at most that.
    // The target is captured now: switching program before it fires must not
    // write this text into the program she just opened.
    onChange: content => {
      const id = currentId;
      const kind = currentKind;
      const name = document.getElementById('name').value;

      if (wasm.stepping()) {
        stopStepping();
      }

      clearTimeout(timer);
      timer = setTimeout(() => save(id, kind, name, content), 1000);

      clearTimeout(drawing);
      drawing = setTimeout(updateMirror, 400);
    },
  });

  setupRibbons();
}

// Whether the bands around each block are drawn. The choice is this
// browser's, not the program's, and private storage can refuse to keep it,
// so a failure here only means it is forgotten by the next visit.
const RIBBONS_KEY = 'fairy-lights.ribbons';

function setupRibbons() {
  const toggle = document.getElementById('ribbons');

  let wanted = true;

  try {
    wanted = window.localStorage.getItem(RIBBONS_KEY) !== 'off';
  } catch {
    // Nothing kept: the bands are drawn, as they are for a first visit.
  }

  toggle.checked = wanted;
  codeEditor.showRibbons(wanted);

  toggle.addEventListener('change', () => {
    codeEditor.showRibbons(toggle.checked);

    try {
      window.localStorage.setItem(RIBBONS_KEY, toggle.checked ? 'on' : 'off');
    } catch {
      // Forgotten by the next visit, which is no reason to refuse now.
    }
  });
}

// Walking the program a line at a time. Play is the same thing on a timer:
// the pace is hers rather than the lights', which is the point of it.
function setupStepper() {
  document.getElementById('step').addEventListener('click', onStep);
  document.getElementById('step-play').addEventListener('click', onPlay);
  document.getElementById('step-stop').addEventListener('click', stopStepping);

  document.getElementById('step-speed').addEventListener('input', () => {
    if (playing !== null) {
      startPlaying();
    }
  });
}

function onStep() {
  if (!wasm.stepping()) {
    if (!beginStepping()) {
      return;
    }

    showStep(wasm.current_line());
    return;
  }

  pause();
  showStep(wasm.step_line());
}

function onPlay() {
  if (playing !== null) {
    pause();
    return;
  }

  if (!wasm.stepping() && !beginStepping()) {
    return;
  }

  startPlaying();
}

// Compiles the text and holds the program on its first line.
function beginStepping() {
  setError(null);

  try {
    wasm.start_stepping(codeEditor.getValue());
  } catch (error) {
    reportFailure(error);
    return false;
  }

  lastValues = new Map();

  document.getElementById('step-stop').disabled = false;
  document.getElementById('step-variables').hidden = false;

  return true;
}

function startPlaying() {
  clearInterval(playing);

  const every = Number(document.getElementById('step-speed').value);

  playing = setInterval(() => showStep(wasm.step_line()), every);
  document.getElementById('step-play').textContent = 'Pause';
}

function pause() {
  clearInterval(playing);
  playing = null;
  document.getElementById('step-play').textContent = 'Play';
}

function stopStepping() {
  pause();
  wasm.stop_stepping();

  codeEditor.showStep(null);

  document.getElementById('step-stop').disabled = true;
  document.getElementById('step-state').textContent = '';

  const variables = document.getElementById('step-variables');
  variables.hidden = true;
  variables.textContent = '';
}

// The line about to run, highlighted, with what the program holds beside it.
function showStep(line) {
  if (line === undefined || line === null) {
    pause();
    document.getElementById('step-state').textContent = 'finished';
    codeEditor.showStep(null);
    showVariables();
    return;
  }

  document.getElementById('step-state').textContent = `line ${line}`;

  codeEditor.showStep(line);
  showVariables();
}

function showVariables() {
  const box = document.getElementById('step-variables');
  const locals = JSON.parse(wasm.locals());

  box.textContent = '';

  for (const { name, value } of locals) {
    const row = document.createElement('div');
    const label = document.createElement('span');
    const held = document.createElement('span');

    label.textContent = name;
    held.textContent = String(value);

    if (lastValues.size && held.textContent !== lastValues.get(name)) {
      row.className = 'changed';
    }

    row.append(label, held);
    box.append(row);
  }

  lastValues = new Map(locals.map(({ name, value }) => [name, String(value)]));
}

function checkSingleTopBlock() {
  const tops = workspace.getTopBlocks(true);
  if (tops.length !== 1) {
    throw new Error('Only one top block allowed');
  }
}

function run() {
  setError(null);
  stopStepping();

  let bytecode;
  try {
    bytecode = currentKind === KIND_CODE ? compileSource() : compileBlocks();
  } catch (error) {
    reportFailure(error);
    return;
  }

  document.getElementById('bytecode').value = bytecode;

  wasm.execute(bytecode);
}

function compileBlocks() {
  checkSingleTopBlock();

  const variables = Blockly.Variables.allUsedVarModels(workspace).map(variable => variable.name);
  const body = JSON.parse(generator.workspaceToCode(workspace));

  return wasm.compile(JSON.stringify({ variables, body }));
}

function compileSource() {
  return wasm.compile_source(codeEditor.getValue());
}

// A problem in the text has a place to point at. Everything else, a program
// too big for the lights included, is said plainly in the same box.
function reportFailure(error) {
  if (currentKind === KIND_CODE && showDiagnostic(codeEditor.getValue())) {
    return;
  }

  setError(String(error.message || error));
}

// The editor underlines the same problem; this puts it in the error box too,
// where it is visible without hovering.
function showDiagnostic(source) {
  const reported = wasm.diagnose_source(source);

  if (!reported) {
    setError(null);
    return false;
  }

  const { line, column, message, hint } = JSON.parse(reported);
  setError(`line ${line}, column ${column}: ${message}` + (hint ? `\ntry: ${hint}` : ''));

  return true;
}

function setError(text) {
  const box = document.getElementById('error');

  box.textContent = text || '';
  box.hidden = !text;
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
    return codeEditor.getValue();
  }

  return Blockly.serialization.workspaces.save(workspace);
}

async function setCurrent(id) {
  stopStepping();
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
    codeEditor.setValue(typeof item.content === 'string' ? item.content : '');
    codeEditor.refresh();
    mirrorWorkspace().clear();
    updateMirror();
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

  setError(null);

  document.getElementById('blockly').style.display = isCode ? 'none' : '';
  document.getElementById('code').style.display = isCode ? 'flex' : 'none';
  document.getElementById('mirror').style.display = isCode ? 'flex' : 'none';

  // Both act on the block workspace, so a code program does not show them.
  document.getElementById('show-code').hidden = isCode;
  document.getElementById('convert-code').hidden = isCode;

  if (isCode) {
    workspace.clear();
    Blockly.svgResize(mirrorWorkspace());
    return;
  }

  stopStepping();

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
