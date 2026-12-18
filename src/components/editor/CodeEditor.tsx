import { useEffect, useRef } from "react";
import { Annotation, Compartment, EditorState, type Extension } from "@codemirror/state";
import {
  EditorView,
  drawSelection,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { bracketMatching, indentOnInput, indentUnit, syntaxHighlighting } from "@codemirror/language";
import { python } from "@codemirror/lang-python";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import { editorHighlight, editorTheme } from "./editorTheme";

/** Marks a document change that came from the parent (a reload), not from the user typing. */
const fromOutside = Annotation.define<boolean>();

function baseExtensions(language: Extension): Extension[] {
  return [
    lineNumbers(),
    highlightActiveLineGutter(),
    highlightActiveLine(),
    history(),
    drawSelection(),
    indentUnit.of("    "),
    indentOnInput(),
    bracketMatching(),
    search({ top: true }),
    highlightSelectionMatches(),
    language,
    syntaxHighlighting(editorHighlight),
    editorTheme,
    keymap.of([...searchKeymap, ...historyKeymap, ...defaultKeymap, indentWithTab]),
  ];
}

export interface CodeEditorProps {
  /** Identifies the open file: switching it swaps the document and keeps each file's undo history. */
  docKey: string;
  value: string;
  readOnly?: boolean;
  ariaLabel: string;
  onChange: (text: string) => void;
  onSave: () => void;
  /** The language mode; Python when omitted. */
  language?: Extension;
}

/**
 * CodeMirror 6 editor for one file at a time. The text is owned by the parent
 * (`value`); this component pushes user edits up through `onChange` and applies
 * outside changes (a reload from disk) without reporting them back.
 */
export function CodeEditor({ docKey, value, readOnly = false, ariaLabel, onChange, onSave, language }: CodeEditorProps) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const states = useRef(new Map<string, EditorState>());
  const current = useRef(docKey);
  const mode = useRef(new Compartment());
  // Fixed for the life of the editor (one editor per language on screen).
  const languageExtension = useRef<Extension>(language ?? python());

  const onChangeRef = useRef(onChange);
  const onSaveRef = useRef(onSave);
  onChangeRef.current = onChange;
  onSaveRef.current = onSave;

  const modeExtension = (locked: boolean): Extension => [
    EditorState.readOnly.of(locked),
    EditorView.editable.of(!locked),
    EditorView.contentAttributes.of({ "aria-label": ariaLabel, "aria-readonly": locked ? "true" : "false" }),
  ];

  const buildState = (doc: string, locked: boolean): EditorState =>
    EditorState.create({
      doc,
      extensions: [
        baseExtensions(languageExtension.current),
        mode.current.of(modeExtension(locked)),
        keymap.of([
          {
            key: "Mod-s",
            preventDefault: true,
            run: () => {
              onSaveRef.current();
              return true;
            },
          },
        ]),
        EditorView.updateListener.of((update) => {
          if (!update.docChanged) return;
          if (update.transactions.some((tr) => tr.annotation(fromOutside))) return;
          onChangeRef.current(update.state.doc.toString());
        }),
      ],
    });

  // Mount once.
  useEffect(() => {
    if (!host.current) return;
    const created = new EditorView({ state: buildState(value, readOnly), parent: host.current });
    view.current = created;
    const store = states.current;
    return () => {
      created.destroy();
      view.current = null;
      store.clear();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Another file: park the state of the old one and restore (or build) the new one.
  useEffect(() => {
    const editor = view.current;
    if (!editor || current.current === docKey) return;
    states.current.set(current.current, editor.state);
    current.current = docKey;
    editor.setState(states.current.get(docKey) ?? buildState(value, readOnly));
    // A parked state keeps the lock it had; bring it up to date.
    editor.dispatch({ effects: mode.current.reconfigure(modeExtension(readOnly)) });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [docKey]);

  // The parent changed the text (a reload from disk): replace without echoing it back.
  useEffect(() => {
    const editor = view.current;
    if (!editor) return;
    const text = editor.state.doc.toString();
    if (text === value) return;
    editor.dispatch({
      changes: { from: 0, to: text.length, insert: value },
      annotations: fromOutside.of(true),
    });
  }, [value, docKey]);

  useEffect(() => {
    view.current?.dispatch({ effects: mode.current.reconfigure(modeExtension(readOnly)) });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [readOnly, ariaLabel]);

  return <div ref={host} className="h-full min-h-0 overflow-hidden" data-testid="code-editor" />;
}
