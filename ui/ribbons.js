// A block in text is held together by nothing but indentation. These are
// the bands a Blockly block drew around its body: one coloured bar down the
// left of every block, in that block's own colour, and hovering lights the
// whole of the one the mouse is in.
//
// The bands come from the text, not from a parsed program, so they are still
// there while she is halfway through typing a line and nothing parses.

import { StateEffect, StateField } from '@codemirror/state';
import { Decoration, EditorView } from '@codemirror/view';

// Blockly's own category colours, so the text and the picture agree.
const COLOURS = {
  loop: [91, 165, 91],
  branch: [91, 128, 165],
  function: [153, 91, 165],
};

function shade(kind, alpha) {
  const [red, green, blue] = COLOURS[kind];

  return `rgba(${red}, ${green}, ${blue}, ${alpha})`;
}

const KINDS = {
  for: 'loop',
  while: 'loop',
  until: 'loop',
  repeat: 'loop',
  if: 'branch',
  elif: 'branch',
  else: 'branch',
  def: 'function',
};

const OPENS_A_BLOCK = /:\s*(#.*)?$/;

// Blank lines and comments say nothing about the shape of the program, so
// they neither open a block nor close one.
function readLines(doc) {
  const lines = [];

  for (let number = 1; number <= doc.lines; number += 1) {
    const { text } = doc.line(number);
    const content = text.trim();

    if (!content || content.startsWith('#')) {
      lines.push(null);
      continue;
    }

    lines.push({
      indent: text.length - text.trimStart().length,
      opens: OPENS_A_BLOCK.test(text),
      kind: KINDS[content.match(/^[A-Za-z_]+/)?.[0]],
    });
  }

  return lines;
}

// Every block, as the lines it covers: its own line and the deeper ones
// under it, up to the first line that steps back out.
export function outline(doc) {
  const lines = readLines(doc);
  const blocks = [];

  lines.forEach((line, index) => {
    if (!line || !line.opens || !line.kind) {
      return;
    }

    let last = index;

    for (let after = index + 1; after < lines.length; after += 1) {
      const next = lines[after];

      if (!next) {
        continue;
      }
      if (next.indent <= line.indent) {
        break;
      }

      last = after;
    }

    // A header with nothing under it yet is a line she is still writing.
    if (last > index) {
      blocks.push({ kind: line.kind, indent: line.indent, from: index + 1, to: last + 1 });
    }
  });

  return blocks;
}

// The block she is pointing at: the deepest one that covers that line.
function innermost(blocks, line) {
  let found = null;

  for (const block of blocks) {
    if (line >= block.from && line <= block.to && (!found || block.indent > found.indent)) {
      found = block;
    }
  }

  return found;
}

// The bars are background layers: one narrow stripe per block the line is
// inside, at that block's own indentation, and a wash over the one she is
// pointing at. Backgrounds stack, so a line deep in the program draws one
// stripe for every block around it.
//
// A stripe sits in the gap the editor already leaves before the text, so
// nothing moves to make room for it and every level keeps the same gap:
// the bar for a block at four spaces is four characters further in, and so
// is its text.
function lineStyle(here, lit) {
  const layers = [];
  const positions = [];
  const sizes = [];

  for (const block of here) {
    const colour = shade(block.kind, block === lit ? 1 : 0.4);

    layers.push(`linear-gradient(${colour}, ${colour})`);
    positions.push(`${block.indent}ch 0`);
    sizes.push('3px 100%');
  }

  if (lit) {
    const wash = shade(lit.kind, 0.08);

    layers.push(`linear-gradient(${wash}, ${wash})`);
    positions.push(`${lit.indent}ch 0`);
    sizes.push('100% 100%');
  }

  return [
    `background-image: ${layers.join(', ')}`,
    `background-position: ${positions.join(', ')}`,
    `background-size: ${sizes.join(', ')}`,
    'background-repeat: no-repeat',
  ].join('; ');
}

// Every line that is inside something, with the CSS that draws its bands.
// Exported so the bands can be checked without a browser to look at.
export function ribbonStyles(doc, hovered = null) {
  const blocks = outline(doc);
  const lit = hovered === null ? null : innermost(blocks, hovered);
  const styles = [];

  for (let number = 1; number <= doc.lines; number += 1) {
    const here = blocks.filter(block => number >= block.from && number <= block.to);

    if (!here.length) {
      continue;
    }

    const inside = lit && number >= lit.from && number <= lit.to ? lit : null;

    styles.push({ line: number, style: lineStyle(here, inside) });
  }

  return styles;
}

function decorate(state, hovered) {
  const marks = ribbonStyles(state.doc, hovered).map(({ line, style }) =>
    Decoration.line({ attributes: { style } }).range(state.doc.line(line).from));

  return Decoration.set(marks);
}

const hover = StateEffect.define();

const ribbonField = StateField.define({
  create: state => ({ hovered: null, decorations: decorate(state, null) }),

  update(ribbons, transaction) {
    let hovered = ribbons.hovered;

    for (const effect of transaction.effects) {
      if (effect.is(hover)) {
        hovered = effect.value;
      }
    }

    if (!transaction.docChanged && hovered === ribbons.hovered) {
      return ribbons;
    }

    return { hovered, decorations: decorate(transaction.state, hovered) };
  },

  provide: field => EditorView.decorations.from(field, ribbons => ribbons.decorations),
});

// Only a change of line is worth redrawing for, not every pixel the mouse
// moves across one.
const followTheMouse = EditorView.domEventHandlers({
  mousemove(event, view) {
    const position = view.posAtCoords({ x: event.clientX, y: event.clientY });
    const line = position === null ? null : view.state.doc.lineAt(position).number;

    if (line !== view.state.field(ribbonField).hovered) {
      view.dispatch({ effects: hover.of(line) });
    }
  },

  mouseleave(event, view) {
    if (view.state.field(ribbonField).hovered !== null) {
      view.dispatch({ effects: hover.of(null) });
    }
  },
});

export const ribbons = [ribbonField, followTheMouse];
