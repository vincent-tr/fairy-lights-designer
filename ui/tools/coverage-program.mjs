// A blocks program that reaches the corners her own programs never visit:
// repeat, until, elif, break, continue, or, not, power, rand, constrain,
// the three colour readers and the false literal.
//
// It is nonsense to look at on the strip. Its only job is to be one more
// fixture in the differential corpus, so the parser is measured against the
// block editor over the whole language rather than over the parts she uses.
//
// Written as a builder rather than as workspace JSON because the JSON is four
// levels of nesting deep and nobody would be able to change it.

const NAME = 'zz coverage';

let nextId = 0;

function id() {
  nextId += 1;
  return `cov${String(nextId).padStart(3, '0')}`;
}

function block(type, { fields, inputs, extraState } = {}) {
  const node = { type, id: id() };

  if (extraState) {
    node.extraState = extraState;
  }
  if (fields) {
    node.fields = fields;
  }
  if (inputs) {
    node.inputs = Object.fromEntries(
      Object.entries(inputs).map(([name, child]) => [name, { block: child }]),
    );
  }

  return node;
}

// Statements are a linked list in Blockly, not an array.
function chain(statements) {
  for (let index = 0; index < statements.length - 1; index += 1) {
    statements[index].next = { block: statements[index + 1] };
  }

  return statements[0];
}

const num = value => block('math_number', { fields: { NUM: value } });
const bool = value => block('logic_boolean', { fields: { BOOL: value ? 'TRUE' : 'FALSE' } });
const get = name => block('variables_get', { fields: { VAR: { id: name } } });
const assign = (name, value) =>
  block('variables_set', { fields: { VAR: { id: name } }, inputs: { VALUE: value } });

const arithmetic = (op, a, b) => block('math_arithmetic', { fields: { OP: op }, inputs: { A: a, B: b } });
const compare = (op, a, b) => block('logic_compare', { fields: { OP: op }, inputs: { A: a, B: b } });
const logic = (op, a, b) => block('logic_operation', { fields: { OP: op }, inputs: { A: a, B: b } });
const negate = value => block('logic_negate', { inputs: { BOOL: value } });

const colour = (type, index) => block('get', { fields: { type }, inputs: { index } });
const light = (index, r, g, b) => block('set', { inputs: { index, r, g, b } });
const sleep = delay => block('sleep', { inputs: { delay } });

const flow = which => block('controls_flow_statements', { fields: { FLOW: which } });

function ifBlock(branches, otherwise) {
  const fields = {};
  const inputs = {};

  branches.forEach(([condition, body], index) => {
    inputs[`IF${index}`] = condition;
    inputs[`DO${index}`] = body;
  });

  if (otherwise) {
    inputs.ELSE = otherwise;
  }

  return block('controls_if', {
    extraState: { elseIfCount: branches.length - 1, hasElse: otherwise ? true : undefined },
    fields,
    inputs,
  });
}

const VARIABLES = ['power', 'bounded', 'picked', 'last', 'scaled', 'half', 'parity', 'tick'];

const body = chain([
  // Every arithmetic operator, including the two the corpus never reaches.
  assign('power', arithmetic('POWER', num(2), num(3))),
  assign('scaled', arithmetic('MULTIPLY', get('power'), num(4))),
  assign('half', arithmetic('DIVIDE', get('scaled'), num(2))),
  assign('parity', block('math_modulo', { inputs: { DIVIDEND: get('half'), DIVISOR: num(3) } })),
  assign('last', arithmetic('MINUS', block('len'), num(1))),

  assign(
    'bounded',
    block('math_constrain', { inputs: { VALUE: get('power'), LOW: num(1), HIGH: num(10) } }),
  ),
  assign('picked', block('math_random_int', { inputs: { FROM: num(0), TO: get('last') } })),
  assign('tick', num(0)),

  // repeat, with break and continue reached through elif and else.
  block('controls_repeat_ext', {
    inputs: {
      TIMES: num(3),
      DO: chain([
        ifBlock(
          [
            [compare('EQ', get('parity'), num(0)), chain([flow('CONTINUE')])],
            [compare('NEQ', get('parity'), num(1)), chain([flow('BREAK')])],
            [
              negate(compare('LT', get('bounded'), num(3))),
              chain([
                light(
                  get('picked'),
                  colour('r', num(0)),
                  colour('g', num(1)),
                  colour('b', get('last')),
                ),
              ]),
            ],
          ],
          chain([sleep(num(10))]),
        ),
      ]),
    },
  }),

  // until, with or and a comparison on each side.
  block('controls_whileUntil', {
    fields: { MODE: 'UNTIL' },
    inputs: {
      BOOL: logic('OR', compare('GT', get('tick'), num(20)), compare('GTE', get('tick'), num(99))),
      DO: chain([
        assign('tick', arithmetic('ADD', get('tick'), num(1))),
        ifBlock([[compare('LTE', get('tick'), num(5)), chain([light(num(0), num(1), num(2), num(3))])]]),
      ]),
    },
  }),

  // A loop the compiler keeps but that never runs, for the false literal.
  block('controls_whileUntil', {
    fields: { MODE: 'WHILE' },
    inputs: { BOOL: bool(false), DO: chain([sleep(num(1))]) },
  }),
]);

const workspace = {
  blocks: { languageVersion: 0, blocks: [body] },
  variables: VARIABLES.map(name => ({ name, id: name })),
};

export default [{ name: NAME, kind: 'blocks', content: workspace }];
