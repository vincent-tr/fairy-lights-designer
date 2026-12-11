import * as Blockly from 'blockly';

// Precedence of the textual language, loosest first. It follows Python, so
// emitted code reads the way she will expect it to.
const PREC = {
  OR: 1,
  AND: 2,
  NOT: 3,
  COMPARE: 4,
  SUM: 5,
  PRODUCT: 6,
  UNARY: 7,
  POWER: 8,
  ATOM: 9,
};

// Blockly's own parenthesising is bypassed: every value block hands back a
// JSON blob at ATOMIC, and this generator decides the brackets itself.
const Order = {
  ATOMIC: 0,
};

class CodeGenerator extends Blockly.CodeGenerator {
  constructor(name = 'fairy-lights-code') {
    super(name);

    this.INDENT = '    ';
  }

  init(workspace) {
    super.init(workspace);

    if (!this.nameDB_) {
      this.nameDB_ = new Blockly.Names();
    } else {
      this.nameDB_.reset();
    }

    this.nameDB_.setVariableMap(workspace.getVariableMap());
    this.nameDB_.populateVariables(workspace);
  }

  scrubNakedValue(value) {
    return JSON.parse(value).text + '\n';
  }

  // The base class stops at one block; a statement stack has to be walked.
  scrub_(block, code, thisOnly = false) {
    const nextBlock = block.nextConnection && block.nextConnection.targetBlock();
    if (!nextBlock || thisOnly) {
      return code;
    }

    return code + this.blockToCode(nextBlock);
  }

  exprToCode(block, field, minPrec) {
    const raw = this.valueToCode(block, field, Order.ATOMIC);
    if (!raw) {
      throw new Error('Missing operand');
    }

    const node = JSON.parse(raw);

    return node.prec < minPrec ? `(${node.text})` : node.text;
  }

  bodyToCode(block, field) {
    const body = this.statementToCode(block, field);
    if (!body) {
      throw new Error('Missing statement');
    }

    return body;
  }
}

export const codeGenerator = new CodeGenerator();

function value(text, prec) {
  return [JSON.stringify({ text, prec }), Order.ATOMIC];
}

codeGenerator.forBlock['logic_compare'] = function(block, generator) {
  const OPERATORS = {
    'EQ': '==',
    'NEQ': '!=',
    'LT': '<',
    'LTE': '<=',
    'GT': '>',
    'GTE': '>=',
  };

  const op = OPERATORS[block.getFieldValue('OP')];
  if (!op) {
    throw new Error('Unknown operator: ' + block.getFieldValue('OP'));
  }

  // Comparisons chain in Python rather than nesting, so a comparison inside a
  // comparison always takes brackets.
  const op1 = generator.exprToCode(block, 'A', PREC.COMPARE + 1);
  const op2 = generator.exprToCode(block, 'B', PREC.COMPARE + 1);

  return value(`${op1} ${op} ${op2}`, PREC.COMPARE);
};

codeGenerator.forBlock['logic_operation'] = function(block, generator) {
  const OPERATORS = {
    'AND': ['and', PREC.AND],
    'OR': ['or', PREC.OR],
  };

  const entry = OPERATORS[block.getFieldValue('OP')];
  if (!entry) {
    throw new Error('Unknown operator: ' + block.getFieldValue('OP'));
  }

  const [op, prec] = entry;
  const op1 = generator.exprToCode(block, 'A', prec);
  const op2 = generator.exprToCode(block, 'B', prec + 1);

  return value(`${op1} ${op} ${op2}`, prec);
};

codeGenerator.forBlock['logic_negate'] = function(block, generator) {
  const operand = generator.exprToCode(block, 'BOOL', PREC.NOT);

  return value(`not ${operand}`, PREC.NOT);
};

codeGenerator.forBlock['logic_boolean'] = function(block, generator) {
  return value(block.getFieldValue('BOOL') === 'TRUE' ? 'True' : 'False', PREC.ATOM);
};

codeGenerator.forBlock['controls_if'] = function(block, generator) {
  let code = '';

  for (let n = 0; block.getInput('IF' + n); ++n) {
    const condition = generator.exprToCode(block, 'IF' + n, PREC.OR);
    const body = generator.bodyToCode(block, 'DO' + n);

    code += `${n === 0 ? 'if' : 'elif'} ${condition}:\n${body}`;
  }

  if (code === '') {
    throw new Error('Missing branches');
  }

  if (block.getInput('ELSE')) {
    code += `else:\n${generator.bodyToCode(block, 'ELSE')}`;
  }

  return code;
};

codeGenerator.forBlock['controls_repeat_ext'] = function(block, generator) {
  const times = generator.exprToCode(block, 'TIMES', PREC.OR);
  const body = generator.bodyToCode(block, 'DO');

  return `repeat ${times}:\n${body}`;
};

codeGenerator.forBlock['controls_whileUntil'] = function(block, generator) {
  const KEYWORDS = {
    'WHILE': 'while',
    'UNTIL': 'until',
  };

  const keyword = KEYWORDS[block.getFieldValue('MODE')];
  if (!keyword) {
    throw new Error('Unknown type: ' + block.getFieldValue('MODE'));
  }

  const condition = generator.exprToCode(block, 'BOOL', PREC.OR);
  const body = generator.bodyToCode(block, 'DO');

  return `${keyword} ${condition}:\n${body}`;
};

codeGenerator.forBlock['controls_for'] = function(block, generator) {
  const variable = generator.getVariableName(block.getFieldValue('VAR'));
  if (!variable) {
    throw new Error('Missing variable');
  }

  const from = generator.exprToCode(block, 'FROM', PREC.OR);
  const to = generator.exprToCode(block, 'TO', PREC.OR);
  const by = generator.exprToCode(block, 'BY', PREC.OR);
  const body = generator.bodyToCode(block, 'DO');

  return `for ${variable} in range(${from}, ${to}, ${by}):\n${body}`;
};

codeGenerator.forBlock['controls_flow_statements'] = function(block) {
  const KEYWORDS = {
    'BREAK': 'break',
    'CONTINUE': 'continue',
  };

  const keyword = KEYWORDS[block.getFieldValue('FLOW')];
  if (!keyword) {
    throw new Error('Unknown type: ' + block.getFieldValue('FLOW'));
  }

  return `${keyword}\n`;
};

codeGenerator.forBlock['math_number'] = function(block) {
  const number = Number(block.getFieldValue('NUM'));

  // A negative number binds like Python's unary minus: tighter than a product,
  // looser than a power, so `(-2) ** 3` keeps its brackets.
  return value(String(number), number < 0 ? PREC.UNARY : PREC.ATOM);
};

codeGenerator.forBlock['math_arithmetic'] = function(block, generator) {
  const OPERATORS = {
    'ADD': ['+', PREC.SUM],
    'MINUS': ['-', PREC.SUM],
    'MULTIPLY': ['*', PREC.PRODUCT],
    'DIVIDE': ['/', PREC.PRODUCT],
    'POWER': ['**', PREC.POWER],
  };

  const entry = OPERATORS[block.getFieldValue('OP')];
  if (!entry) {
    throw new Error('Unknown operator: ' + block.getFieldValue('OP'));
  }

  const [op, prec] = entry;

  // Power associates to the right, the rest to the left.
  const leftMin = prec === PREC.POWER ? prec + 1 : prec;
  const rightMin = prec === PREC.POWER ? prec : prec + 1;

  const op1 = generator.exprToCode(block, 'A', leftMin);
  const op2 = generator.exprToCode(block, 'B', rightMin);

  return value(`${op1} ${op} ${op2}`, prec);
};

codeGenerator.forBlock['math_modulo'] = function(block, generator) {
  const op1 = generator.exprToCode(block, 'DIVIDEND', PREC.PRODUCT);
  const op2 = generator.exprToCode(block, 'DIVISOR', PREC.PRODUCT + 1);

  return value(`${op1} % ${op2}`, PREC.PRODUCT);
};

codeGenerator.forBlock['math_constrain'] = function(block, generator) {
  const value_ = generator.exprToCode(block, 'VALUE', PREC.OR);
  const low = generator.exprToCode(block, 'LOW', PREC.OR);
  const high = generator.exprToCode(block, 'HIGH', PREC.OR);

  return value(`constrain(${value_}, ${low}, ${high})`, PREC.ATOM);
};

codeGenerator.forBlock['math_random_int'] = function(block, generator) {
  const min = generator.exprToCode(block, 'FROM', PREC.OR);
  const max = generator.exprToCode(block, 'TO', PREC.OR);

  return value(`rand(${min}, ${max})`, PREC.ATOM);
};

codeGenerator.forBlock['variables_get'] = function(block, generator) {
  return value(generator.getVariableName(block.getFieldValue('VAR')), PREC.ATOM);
};

codeGenerator.forBlock['variables_set'] = function(block, generator) {
  const variable = generator.getVariableName(block.getFieldValue('VAR'));
  const expression = generator.exprToCode(block, 'VALUE', PREC.OR);

  return `${variable} = ${expression}\n`;
};

codeGenerator.forBlock['len'] = function() {
  return value('len()', PREC.ATOM);
};

codeGenerator.forBlock['get'] = function(block, generator) {
  const FUNCTIONS = {
    'r': 'red',
    'g': 'green',
    'b': 'blue',
  };

  const fn = FUNCTIONS[block.getFieldValue('type')];
  if (!fn) {
    throw new Error('Unknown colour: ' + block.getFieldValue('type'));
  }

  const index = generator.exprToCode(block, 'index', PREC.OR);

  return value(`${fn}(${index})`, PREC.ATOM);
};

codeGenerator.forBlock['set'] = function(block, generator) {
  const index = generator.exprToCode(block, 'index', PREC.OR);
  const red = generator.exprToCode(block, 'r', PREC.OR);
  const green = generator.exprToCode(block, 'g', PREC.OR);
  const blue = generator.exprToCode(block, 'b', PREC.OR);

  return `set(${index}, ${red}, ${green}, ${blue})\n`;
};

codeGenerator.forBlock['sleep'] = function(block, generator) {
  const delay = generator.exprToCode(block, 'delay', PREC.OR);

  return `sleep(${delay})\n`;
};
