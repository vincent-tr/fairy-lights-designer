// The editor for a code program: colours, indentation that follows the
// language, and the parser's own diagnostic underlined where it happened.

import { EditorState, StateEffect, StateField } from '@codemirror/state';
import {
  Decoration,
  EditorView,
  WidgetType,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
} from '@codemirror/view';
import {
  defaultKeymap,
  history,
  historyKeymap,
  indentWithTab,
} from '@codemirror/commands';
import {
  HighlightStyle,
  StreamLanguage,
  bracketMatching,
  indentService,
  indentUnit,
  syntaxHighlighting,
} from '@codemirror/language';
import { linter, lintGutter } from '@codemirror/lint';
import { tags } from '@lezer/highlight';

// The lexer refuses tabs, so every level is spaces and so is the tab key.
const INDENT = '    ';

// Mirrors the keyword table in runtime/src/lang/lexer.rs.
const KEYWORDS = new Set([
  'def', 'return', 'if', 'elif', 'else', 'while', 'until', 'repeat', 'for',
  'in', 'break', 'continue', 'and', 'or', 'not',
]);
const BOOLEANS = new Set(['True', 'False']);

// Mirrors BUILTINS in runtime/src/lang/parser.rs.
const ACTIONS = new Set([
  'set', 'sleep', 'len', 'red', 'green', 'blue', 'rand', 'constrain', 'range',
]);

// Two characters before one, so '**' never reads as two '*'.
const LONG_OPERATORS = ['**', '==', '!=', '<=', '>='];
const SHORT_OPERATORS = '+-*/%<>=';

const OPENS_A_BLOCK = /:\s*(#.*)?$/;

const language = StreamLanguage.define({
  name: 'fairylights',

  token(stream) {
    if (stream.eatSpace()) {
      return null;
    }

    if (stream.peek() === '#') {
      stream.skipToEnd();
      return 'comment';
    }

    if (/[0-9]/.test(stream.peek())) {
      stream.eatWhile(/[0-9]/);
      return 'number';
    }

    if (/[A-Za-z_]/.test(stream.peek())) {
      stream.eatWhile(/[A-Za-z0-9_]/);
      const word = stream.current();

      if (KEYWORDS.has(word)) {
        return 'keyword';
      }
      if (BOOLEANS.has(word)) {
        return 'atom';
      }
      if (ACTIONS.has(word)) {
        return 'action';
      }

      return 'variableName';
    }

    for (const operator of LONG_OPERATORS) {
      if (stream.match(operator)) {
        return 'operator';
      }
    }

    const character = stream.next();

    return SHORT_OPERATORS.includes(character) ? 'operator' : 'punctuation';
  },

  tokenTable: { action: tags.function(tags.variableName) },

  languageData: { commentTokens: { line: '#' } },
});

// The same three colours as the Show code button, so the two agree.
const highlight = HighlightStyle.define([
  { tag: tags.keyword, color: '#C2185B', fontWeight: 'bold' },
  { tag: tags.function(tags.variableName), color: '#8E44AD' },
  { tag: tags.variableName, color: '#378ADD' },
  { tag: tags.number, color: '#EF9F27' },
  { tag: tags.atom, color: '#EF9F27' },
  { tag: tags.operator, color: '#888780' },
  { tag: tags.punctuation, color: '#888780' },
  { tag: tags.comment, color: '#7A7A7A', fontStyle: 'italic' },
]);

// A new line sits under the one above, one level deeper after a ':'. Blank
// and comment lines say nothing about depth, so they are stepped over.
export function indentForLine(doc, lineNumber) {
  for (let number = lineNumber - 1; number >= 1; number -= 1) {
    const { text } = doc.line(number);
    const content = text.trim();

    if (!content || content.startsWith('#')) {
      continue;
    }

    const indent = text.length - text.trimStart().length;

    return OPENS_A_BLOCK.test(text) ? indent + INDENT.length : indent;
  }

  return 0;
}

const followTheLineAbove = indentService.of((context, position) =>
  indentForLine(context.state.doc, context.state.doc.lineAt(position).number));

const theme = EditorView.theme({
  '&': { height: '100%', fontSize: '15px' },
  '.cm-scroller': { fontFamily: 'monospace' },
  '&.cm-focused': { outline: 'none' },
});

// The parser counts lines and columns from 1 and says how much to underline.
// Past the end of a line it lands on the line end rather than running on.
export function diagnosticRange(doc, reported) {
  const target = doc.line(Math.min(Math.max(reported.line, 1), doc.lines));
  const from = Math.min(target.from + Math.max(reported.column, 1) - 1, target.to);
  const to = Math.min(from + Math.max(reported.length, 1), target.to);

  return { from, to: Math.max(to, from) };
}

// The parser reports one problem at a time, placed well enough to underline.
function diagnosticsFrom(diagnose) {
  return linter(view => {
    const reported = diagnose(view.state.doc.toString());
    if (!reported) {
      return [];
    }

    const { message, hint } = reported;
    const { from, to } = diagnosticRange(view.state.doc, reported);

    return [{
      from,
      to,
      severity: 'error',
      message: hint ? `${message}\ntry: ${hint}` : message,
      renderMessage: () => {
        const box = document.createElement('div');
        box.textContent = message;

        if (hint) {
          const line = document.createElement('div');
          line.className = 'cm-hint';
          line.textContent = `try: ${hint}`;
          box.appendChild(line);
        }

        return box;
      },
    }];
  }, { delay: 300 });
}

// Where the program has got to, and what each line it sets is holding now.
const showStep = StateEffect.define();

class ValueWidget extends WidgetType {
  constructor(text) {
    super();
    this.text = text;
  }

  eq(other) {
    return other.text === this.text;
  }

  toDOM() {
    const span = document.createElement('span');
    span.className = 'cm-value';
    span.textContent = this.text;

    return span;
  }
}

function stepDecorations(state, step) {
  if (!step) {
    return Decoration.none;
  }

  const marks = [];
  const lines = state.doc.lines;

  if (step.line >= 1 && step.line <= lines) {
    marks.push(
      Decoration.line({ class: 'cm-step-line' }).range(state.doc.line(step.line).from),
    );
  }

  for (const { line, name, value } of step.values || []) {
    if (line < 1 || line > lines) {
      continue;
    }

    marks.push(
      Decoration.widget({
        widget: new ValueWidget(`  ${name} = ${value}`),
        side: 1,
      }).range(state.doc.line(line).to),
    );
  }

  return Decoration.set(marks, true);
}

const stepField = StateField.define({
  create: () => Decoration.none,

  update(decorations, transaction) {
    for (const effect of transaction.effects) {
      if (effect.is(showStep)) {
        return stepDecorations(transaction.state, effect.value);
      }
    }

    // An edit means the run no longer matches the text, and index.js stops
    // the stepper; dropping them here keeps the two from disagreeing.
    return transaction.docChanged ? Decoration.none : decorations;
  },

  provide: field => EditorView.decorations.from(field),
});

export function createCodeEditor({ parent, diagnose, onChange }) {
  const extensions = [
    lineNumbers(),
    highlightActiveLine(),
    highlightActiveLineGutter(),
    history(),
    bracketMatching(),
    indentUnit.of(INDENT),
    followTheLineAbove,
    language,
    syntaxHighlighting(highlight),
    lintGutter(),
    diagnosticsFrom(diagnose),
    stepField,
    theme,
    keymap.of([indentWithTab, ...defaultKeymap, ...historyKeymap]),
    EditorView.updateListener.of(update => {
      if (update.docChanged) {
        onChange(update.state.doc.toString());
      }
    }),
  ];

  const view = new EditorView({
    parent,
    state: EditorState.create({ doc: '', extensions }),
  });

  return {
    getValue: () => view.state.doc.toString(),

    // Opening another program is not an edit, so it starts a fresh state:
    // undo must not reach back and write the previous program's text here.
    setValue(text) {
      view.setState(EditorState.create({ doc: text, extensions }));
    },

    focus: () => view.focus(),
    refresh: () => view.requestMeasure(),

    // step is { line, values } while stepping, or null to clear it.
    showStep(step) {
      view.dispatch({ effects: showStep.of(step) });

      if (step && step.line >= 1 && step.line <= view.state.doc.lines) {
        view.dispatch({
          effects: EditorView.scrollIntoView(view.state.doc.line(step.line).from, {
            y: 'nearest',
          }),
        });
      }
    },
  };
}
