// Checks the shape the nesting ribbons are drawn from.
//
//   node ui/tools/check-ribbons.mjs
//
// The bands come from the text rather than from a parsed program, so what
// they cover has to be right on its own: blank lines and comments inside a
// block must not cut it short, and ones after it must not stretch it.

import { outline, ribbonStyles } from '../ribbons.js';

// Everything outline() reads of a CodeMirror document.
function docOf(source) {
  const texts = source.split('\n');

  return { lines: texts.length, line: number => ({ text: texts[number - 1] }) };
}

let failed = 0;

function check(name, source, expected) {
  const found = outline(docOf(source));
  const same = JSON.stringify(found) === JSON.stringify(expected);

  console.log(`${same ? 'ok  ' : 'FAIL'} ${name}${same ? '' : `: ${JSON.stringify(found)}`}`);

  if (!same) {
    failed += 1;
  }
}

check('a loop covers its body', `for i in range(0, 3, 1):
    set(i, 0, 0, 0)
    sleep(10)
sleep(100)`, [{ kind: 'loop', indent: 0, from: 1, to: 3 }]);

check('nesting gives a band each', `while True:
    if x > 1:
        sleep(1)`, [
  { kind: 'loop', indent: 0, from: 1, to: 3 },
  { kind: 'branch', indent: 4, from: 2, to: 3 },
]);

check('a blank line inside does not end it', `while True:
    sleep(1)

    sleep(2)`, [{ kind: 'loop', indent: 0, from: 1, to: 4 }]);

check('a blank line after it does not extend it', `while True:
    sleep(1)

sleep(2)`, [{ kind: 'loop', indent: 0, from: 1, to: 2 }]);

check('a comment line inside is covered', `while True:
    # wait
    sleep(1)`, [{ kind: 'loop', indent: 0, from: 1, to: 3 }]);

check('a header with nothing under it draws nothing', 'while True:', []);

check('def is its own colour', `def wipe():
    sleep(1)`, [{ kind: 'function', indent: 0, from: 1, to: 2 }]);

check('if and else are each their own band', `if x > 1:
    sleep(1)
else:
    sleep(2)`, [
  { kind: 'branch', indent: 0, from: 1, to: 2 },
  { kind: 'branch', indent: 0, from: 3, to: 4 },
]);

check('a trailing comment after the colon still opens', `while True:  # go
    sleep(1)`, [{ kind: 'loop', indent: 0, from: 1, to: 2 }]);

check('a plain program has no bands', `x = 1
set(0, 1, 2, 3)`, []);

const nested = docOf(`while True:
    if x > 1:
        sleep(1)`);

function styles(doc, hovered) {
  return ribbonStyles(doc, hovered).map(({ line, style }) => [
    line,
    (style.match(/linear-gradient/g) || []).length,
    [...style.matchAll(/(\d+)ch/g)].map(at => at[1]).join('|'),
  ]);
}

function same(name, found, expected) {
  const alike = JSON.stringify(found) === JSON.stringify(expected);

  console.log(`${alike ? 'ok  ' : 'FAIL'} ${name}${alike ? '' : `: ${JSON.stringify(found)}`}`);

  if (!alike) {
    failed += 1;
  }
}

// One bar per block the line is inside, each at its own indentation.
same('a bar for every block around the line', styles(nested, null), [
  [1, 1, '0'],
  [2, 2, '0|4'],
  [3, 2, '0|4'],
]);

// Pointing at the inner block adds the wash over its lines, and nowhere else.
same('hovering lights the inner block only', styles(nested, 3), [
  [1, 1, '0'],
  [2, 3, '0|4|4'],
  [3, 3, '0|4|4'],
]);

same('hovering the header lights the outer block', styles(nested, 1), [
  [1, 2, '0|0'],
  [2, 3, '0|4|0'],
  [3, 3, '0|4|0'],
]);

const lit = ribbonStyles(nested, 3).find(({ line }) => line === 3).style;

same('the block she points at is the solid one',
  [lit.includes('rgba(91, 128, 165, 1)'), lit.includes('rgba(91, 165, 91, 0.4)')],
  [true, true]);

console.log(failed ? `\n${failed} failed` : '\nall pass');
process.exit(failed ? 1 : 0);
