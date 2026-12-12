// The other direction from generator.js: a program back into the blocks that
// would have produced it, so text she typed still has a picture.
//
// It is only ever looked at, never edited, which is what lets it refuse. The
// language has grown past the block editor, and a program reaching for
// something with no block gets told so rather than shown a picture that means
// something else.

const COMPARE = { eq: 'EQ', neq: 'NEQ', lt: 'LT', lte: 'LTE', gt: 'GT', gte: 'GTE' };
const LOGIC = { and: 'AND', or: 'OR' };
const ARITHMETIC = { add: 'ADD', sub: 'MINUS', mul: 'MULTIPLY', div: 'DIVIDE', pow: 'POWER' };
const COLORS = { red: 'r', green: 'g', blue: 'b' };

// What the block editor has no block for, named the way she would say it.
const NO_BLOCK = {
  def: 'functions',
  call: 'functions',
  return: 'functions',
  'set-variables': 'a line that sets several names at once',
  naked: 'a line that works something out and then drops it',
};

class NoPicture extends Error {}

// The workspace that draws this program, or the reason it cannot be drawn.
export function blocksFromProgram(program) {
  nextId = 0;

  try {
    return {
      workspace: {
        blocks: { languageVersion: 0, blocks: [chain(statements(program.body))] },
        variables: program.variables.map(name => ({ name, id: name })),
      },
    };
  } catch (error) {
    if (error instanceof NoPicture) {
      return { reason: error.message };
    }

    throw error;
  }
}

let nextId = 0;

function id() {
  nextId += 1;

  return `mirror${String(nextId).padStart(4, '0')}`;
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
function chain(blocks) {
  for (let index = 0; index < blocks.length - 1; index += 1) {
    blocks[index].next = { block: blocks[index + 1] };
  }

  return blocks[0];
}

function statements(node) {
  // The line a statement was written on means nothing to a block.
  if (node.type === 'at-line') {
    return statements(node.body);
  }

  if (node.type === 'sequence') {
    return node.items.flatMap(statements);
  }

  return [statement(node)];
}

function body(node) {
  return chain(statements(node));
}

function statement(node) {
  switch (node.type) {
    case 'if':
      return conditional(node);

    case 'repeat':
      return block('controls_repeat_ext', {
        inputs: { TIMES: value(node.times), DO: body(node.body) },
      });

    case 'while':
    case 'until':
      return block('controls_whileUntil', {
        fields: { MODE: node.type === 'while' ? 'WHILE' : 'UNTIL' },
        inputs: { BOOL: value(node.condition), DO: body(node.body) },
      });

    case 'for':
      return block('controls_for', {
        fields: { VAR: { id: node.variable } },
        inputs: {
          FROM: value(node.from),
          TO: value(node.to),
          BY: value(node.by),
          DO: body(node.body),
        },
      });

    case 'break':
      return block('controls_flow_statements', { fields: { FLOW: 'BREAK' } });

    case 'continue':
      return block('controls_flow_statements', { fields: { FLOW: 'CONTINUE' } });

    case 'set-variable':
      return block('variables_set', {
        fields: { VAR: { id: node.variable } },
        inputs: { VALUE: value(node.value) },
      });

    case 'set':
      return block('set', {
        inputs: {
          index: value(node.index),
          r: value(node.red),
          g: value(node.green),
          b: value(node.blue),
        },
      });

    case 'sleep':
      return block('sleep', { inputs: { delay: value(node.delay) } });

    default:
      return refuse(node);
  }
}

// The else branch is the last one and carries no condition, which is also
// how the block numbers its inputs.
function conditional(node) {
  const inputs = {};
  let elseIfCount = 0;
  let hasElse = false;

  node.branches.forEach((branch, index) => {
    if (branch.condition === null || branch.condition === undefined) {
      hasElse = true;
      inputs.ELSE = body(branch.body);
      return;
    }

    inputs[`IF${index}`] = value(branch.condition);
    inputs[`DO${index}`] = body(branch.body);

    if (index > 0) {
      elseIfCount += 1;
    }
  });

  const extraState = {};

  if (elseIfCount > 0) {
    extraState.elseIfCount = elseIfCount;
  }
  if (hasElse) {
    extraState.hasElse = true;
  }

  return block('controls_if', {
    extraState: Object.keys(extraState).length > 0 ? extraState : undefined,
    inputs,
  });
}

function value(node) {
  switch (node.type) {
    case 'literal':
      return block('math_number', { fields: { NUM: node.value } });

    case 'literal-boolean':
      return block('logic_boolean', { fields: { BOOL: node.value ? 'TRUE' : 'FALSE' } });

    case 'get-variable':
      return block('variables_get', { fields: { VAR: { id: node.variable } } });

    case 'len':
      return block('len');

    case 'not':
      return block('logic_negate', { inputs: { BOOL: value(node.value) } });

    case 'compare':
      return operator('logic_compare', COMPARE[node.op], node);

    case 'logic':
      return operator('logic_operation', LOGIC[node.op], node);

    // The remainder has a block of its own rather than an operator setting.
    case 'arithmetic':
      return node.op === 'mod'
        ? block('math_modulo', {
            inputs: { DIVIDEND: value(node.op1), DIVISOR: value(node.op2) },
          })
        : operator('math_arithmetic', ARITHMETIC[node.op], node);

    case 'between':
      return block('math_constrain', {
        inputs: { VALUE: value(node.value), LOW: value(node.low), HIGH: value(node.high) },
      });

    case 'rand':
      return block('math_random_int', {
        inputs: { FROM: value(node.min), TO: value(node.max) },
      });

    case 'get':
      return block('get', {
        fields: { type: COLORS[node.color] },
        inputs: { index: value(node.index) },
      });

    default:
      return refuse(node);
  }
}

function operator(type, op, node) {
  if (!op) {
    throw new NoPicture(`'${node.op}' has no block`);
  }

  return block(type, { fields: { OP: op }, inputs: { A: value(node.op1), B: value(node.op2) } });
}

function refuse(node) {
  throw new NoPicture(`there is no block for ${NO_BLOCK[node.type] || `'${node.type}'`}`);
}
