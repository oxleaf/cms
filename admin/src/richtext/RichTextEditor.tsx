// The rich text editor of a field: Tiptap configured from the field's profile, its toolbar and
// the "Link" popover. Loaded as its own chunk when a form renders its first rich text field.

import {
  EditorContent,
  useEditor,
  useEditorState,
  type Editor,
  type JSONContent,
} from "@tiptap/react";
import {
  Bold,
  Code,
  CodeXml,
  CornerDownLeft,
  Heading1,
  Heading2,
  Heading3,
  Heading4,
  Heading5,
  Heading6,
  Image,
  Italic,
  Link,
  List,
  ListOrdered,
  Minus,
  SquarePlay,
  Strikethrough,
  TextQuote,
  Underline,
  type LucideIcon,
} from "lucide-react";
import { useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { embedOf, type Embed } from "../form/embed";
import { CODE_LANGUAGE } from "../form/validation/richtext";
import { t, type MessageKey } from "../i18n";
import { Icon } from "../ui/Icon";
import { Toolbar, ToolbarToggle } from "../ui/Toolbar";
import { EmbedDialog } from "./EmbedDialog";
import { buildExtensions, type ImageThumbnail } from "./extensions";
import { LinkEditorContext, type LinkAnswer } from "./linkEditor";
import { LinkPopover } from "./LinkPopover";
import { EMPTY_DOC, isBlankDoc, linkOfMark, withLinkObjects } from "./normalize";
import { controlsOf, type ControlName, type RichTextProfile } from "./profile";

export interface RichTextEditorProps {
  /** The editable area's id; its label is the element `<id>-label`. */
  id: string;
  /** The field's label, for the toolbar's name. */
  label: string;
  describedBy: string | undefined;
  invalid: boolean;
  required: boolean;
  disabled: boolean;
  profile: RichTextProfile;
  markOrder: readonly string[];
  schemes: readonly string[];
  /** The stored document. */
  value: unknown;
  /** Writes the editor's document to the form. */
  onChange: (doc: unknown) => void;
  /**
   * The editor cannot hold `doc` (its content check failed): the field shows it read only. From
   * then on the editor writes nothing, so the stored document is never replaced.
   */
  onContentError: (doc: unknown) => void;
  onBlur: () => void;
  /** Registers what writes a scheduled document now, before a save; returns its removal. */
  registerFlush?: (flush: () => void) => () => void;
  /** "Image": opens the asset picker for images; resolves with the chosen asset, or `null`. */
  onPickImage?: () => Promise<string | null>;
  /** What an image node or a video's poster shows for its asset. */
  imageThumbnail?: ImageThumbnail;
}

const CONTROLS: Readonly<Record<ControlName, { key: MessageKey; icon: LucideIcon; name: string }>> =
  {
    bold: { key: "richtext.bold", icon: Bold, name: "bold" },
    italic: { key: "richtext.italic", icon: Italic, name: "italic" },
    underline: { key: "richtext.underline", icon: Underline, name: "underline" },
    strike: { key: "richtext.strike", icon: Strikethrough, name: "strikethrough" },
    code: { key: "richtext.code", icon: Code, name: "code" },
    heading1: { key: "richtext.heading1", icon: Heading1, name: "heading-1" },
    heading2: { key: "richtext.heading2", icon: Heading2, name: "heading-2" },
    heading3: { key: "richtext.heading3", icon: Heading3, name: "heading-3" },
    heading4: { key: "richtext.heading4", icon: Heading4, name: "heading-4" },
    heading5: { key: "richtext.heading5", icon: Heading5, name: "heading-5" },
    heading6: { key: "richtext.heading6", icon: Heading6, name: "heading-6" },
    codeBlock: { key: "richtext.codeBlock", icon: CodeXml, name: "code-xml" },
    horizontalRule: { key: "richtext.horizontalRule", icon: Minus, name: "minus" },
    hardBreak: { key: "richtext.hardBreak", icon: CornerDownLeft, name: "corner-down-left" },
    bulletList: { key: "richtext.bulletList", icon: List, name: "list" },
    orderedList: { key: "richtext.orderedList", icon: ListOrdered, name: "list-ordered" },
    blockquote: { key: "richtext.quote", icon: TextQuote, name: "text-quote" },
    link: { key: "richtext.link", icon: Link, name: "link" },
    image: { key: "richtext.image", icon: Image, name: "image" },
    embed: { key: "richtext.embed", icon: SquarePlay, name: "square-play" },
  };

function isDocument(value: unknown): value is JSONContent {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Insertion buttons have no on/off state. */
function isOn(editor: Editor, control: ControlName): boolean | undefined {
  if (control.startsWith("heading"))
    return editor.isActive("heading", { level: Number(control.at(-1)) });
  if (control === "hardBreak" || control === "horizontalRule" || control === "image")
    return undefined;
  return editor.isActive(control);
}

/** Show the language only for a selection within one code block. */
function codeLanguage(editor: Editor): string | null {
  const { $from, $to } = editor.state.selection;
  if (!$from.sameParent($to) || $from.parent.type.name !== "codeBlock") return null;
  const language: unknown = $from.parent.attrs["language"];
  return typeof language === "string" ? language : "";
}

interface Wiring {
  id: string;
  describedBy: string | undefined;
  invalid: boolean;
  required: boolean;
  disabled: boolean;
}

function attributes(props: Wiring): Record<string, string> {
  const out: Record<string, string> = {
    id: props.id,
    role: "textbox",
    "aria-multiline": "true",
    "aria-labelledby": `${props.id}-label`,
    class:
      "min-h-32 px-3 py-2 text-base text-text outline-none [&_blockquote]:border-l-2 [&_blockquote]:border-border-strong [&_blockquote]:pl-3 [&_code]:rounded-sm [&_code]:bg-surface-sunken [&_code]:px-1 [&_code]:font-mono [&_code]:text-sm [&_h1]:text-2xl [&_h1]:font-semibold [&_h2]:text-xl [&_h2]:font-semibold [&_h3]:text-lg [&_h3]:font-semibold [&_h4]:font-semibold [&_h5]:text-sm [&_h5]:font-semibold [&_h6]:text-xs [&_h6]:font-semibold [&_hr]:my-3 [&_hr]:border-border-default [&_ol]:list-decimal [&_ol]:pl-6 [&_p]:my-1 [&_pre]:my-2 [&_pre]:rounded-md [&_pre]:bg-surface-sunken [&_pre]:p-2 [&_pre_code]:bg-transparent [&_pre_code]:p-0 [&_ul]:list-disc [&_ul]:pl-6",
  };
  if (props.describedBy !== undefined) out["aria-describedby"] = props.describedBy;
  if (props.invalid) out["aria-invalid"] = "true";
  if (props.required) out["aria-required"] = "true";
  if (props.disabled) out["aria-disabled"] = "true";
  return out;
}

/** The editor, its toolbar and its link popover. */
export default function RichTextEditor(props: RichTextEditorProps) {
  const { profile, markOrder, schemes, imageThumbnail } = props;
  const extensions = useMemo(
    () => buildExtensions(profile, markOrder, schemes, imageThumbnail ?? null),
    [profile, markOrder, schemes, imageThumbnail],
  );
  const reflected = useRef<unknown>(props.value);
  const editorRef = useRef<Editor | null>(null);
  // Set once the editor could not hold a document: what it shows then is not the value.
  const failed = useRef(false);
  const latest = useRef(props);
  useLayoutEffect(() => {
    latest.current = props;
  });

  // The form gets the editor's document at most once per animation frame.
  const [writes] = useState(() => {
    let frame: number | null = null;
    const write = (target: Editor) => {
      if (failed.current) return;
      let doc: unknown = withLinkObjects(target.getJSON());
      if (isBlankDoc(doc)) doc = structuredClone(EMPTY_DOC);
      reflected.current = doc;
      latest.current.onChange(doc);
    };
    return {
      schedule(target: Editor) {
        if (frame !== null) return;
        frame = requestAnimationFrame(() => {
          frame = null;
          write(target);
        });
      },
      /** Writes a scheduled document now. */
      flush(target: Editor | null) {
        if (frame === null || target === null) return;
        cancelAnimationFrame(frame);
        frame = null;
        write(target);
      },
      /** Drops a scheduled document: the content was replaced from outside. */
      cancel() {
        if (frame !== null) cancelAnimationFrame(frame);
        frame = null;
      },
    };
  });

  const editor = useEditor(
    {
      extensions,
      content: isDocument(props.value) ? props.value : EMPTY_DOC,
      // A document the schema cannot hold raises a content error instead of loading empty.
      enableContentCheck: true,
      onContentError: () => {
        failed.current = true;
        const doc = latest.current.value;
        // Raised while the editor is created, during render: the field switches after it.
        queueMicrotask(() => {
          latest.current.onContentError(doc);
        });
      },
      editable: !props.disabled,
      editorProps: {
        attributes: attributes(props),
        handleKeyDown: (_view, event) => {
          // Mod+S saves from the window's handler: the form must hold every typed character first.
          if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
            writes.flush(editorRef.current);
          }
          return false;
        },
      },
      onUpdate: ({ editor: updated }) => {
        writes.schedule(updated);
      },
      onBlur: ({ editor: blurred }) => {
        writes.flush(blurred);
        latest.current.onBlur();
      },
    },
    [extensions],
  );
  useLayoutEffect(() => {
    editorRef.current = editor;
  }, [editor]);

  // The attributes and the editable state follow the field's wiring.
  const { id, describedBy, invalid, required, disabled } = props;
  const wiring = useMemo(
    () => attributes({ id, describedBy, invalid, required, disabled }),
    [id, describedBy, invalid, required, disabled],
  );
  useEffect(() => {
    editor.setOptions({ editorProps: { ...editor.options.editorProps, attributes: wiring } });
  }, [editor, wiring]);
  useEffect(() => {
    if (editor.isEditable !== !disabled) editor.setEditable(!disabled, false);
  }, [editor, disabled]);

  // A value replaced from outside (a newer version, a merge, a restore) becomes the content,
  // without an update; the selection stays where it was when that position still exists.
  const value = props.value;
  useEffect(() => {
    if (value === reflected.current) return;
    reflected.current = value;
    writes.cancel();
    const { from, to } = editor.state.selection;
    try {
      editor.commands.setContent(isDocument(value) ? value : EMPTY_DOC, {
        emitUpdate: false,
      });
    } catch {
      failed.current = true;
      latest.current.onContentError(value);
      return;
    }
    const size = editor.state.doc.content.size;
    if (to <= size) editor.commands.setTextSelection({ from, to });
  }, [editor, value, writes]);

  // A save writes a scheduled document first.
  const { registerFlush } = props;
  useEffect(
    () =>
      registerFlush?.(() => {
        writes.flush(editor);
      }),
    [registerFlush, editor, writes],
  );

  // The last typed characters reach the form when the editor goes away.
  useEffect(
    () => () => {
      writes.flush(editor);
    },
    [editor, writes],
  );

  const controls = useMemo(() => controlsOf(profile), [profile]);
  const { pressed, language } = useEditorState({
    editor,
    selector: ({ editor: state }) => ({
      pressed: controls.map((control) => isOn(state, control)),
      language: codeLanguage(state),
    }),
  });

  const override = useContext(LinkEditorContext);
  const [linkOpen, setLinkOpen] = useState(false);
  const [linkCurrent, setLinkCurrent] = useState<Record<string, unknown> | null>(null);
  const [linkButton, setLinkButton] = useState<HTMLButtonElement | null>(null);

  // The "Video" dialog: the selected video, or `null` for a new one.
  const [embedDialog, setEmbedDialog] = useState<{ current: Embed | null } | null>(null);
  const answerEmbed = (embed: Embed | null) => {
    const selected = embedDialog?.current ?? null;
    setEmbedDialog(null);
    if (embed === null) return;
    if (selected === null) editor.commands.insertContent({ type: "embed", attrs: embed });
    else editor.commands.updateAttributes("embed", embed);
  };

  const answer = (reply: LinkAnswer) => {
    setLinkOpen(false);
    if (reply.action === "apply") {
      editor.chain().focus().extendMarkRange("link").setMark("link", reply.link).run();
    } else if (reply.action === "remove") {
      editor.chain().focus().extendMarkRange("link").unsetMark("link").run();
    } else {
      editor.commands.focus();
    }
  };

  const press = (control: ControlName) => {
    const chain = editor.chain().focus();
    switch (control) {
      case "bold":
        chain.toggleBold().run();
        break;
      case "italic":
        chain.toggleItalic().run();
        break;
      case "underline":
        chain.toggleUnderline().run();
        break;
      case "strike":
        chain.toggleStrike().run();
        break;
      case "code":
        chain.toggleCode().run();
        break;
      case "codeBlock":
        chain.toggleCodeBlock().run();
        break;
      case "horizontalRule":
        chain.setHorizontalRule().run();
        break;
      case "hardBreak":
        chain.setHardBreak().run();
        break;
      case "heading1":
      case "heading2":
      case "heading3":
      case "heading4":
      case "heading5":
      case "heading6":
        chain.toggleHeading({ level: Number(control.at(-1)) as 1 | 2 | 3 | 4 | 5 | 6 }).run();
        break;
      case "bulletList":
        chain.toggleBulletList().run();
        break;
      case "orderedList":
        chain.toggleOrderedList().run();
        break;
      case "blockquote":
        chain.toggleBlockquote().run();
        break;
      case "link": {
        const link = editor.isActive("link") ? linkOfMark(editor.getAttributes("link")) : null;
        if (override !== null) {
          void override(link).then(answer);
          break;
        }
        setLinkCurrent(link);
        setLinkOpen(true);
        break;
      }
      case "image": {
        const pick = props.onPickImage;
        if (pick === undefined) break;
        void pick().then((asset) => {
          if (asset === null) {
            editor.commands.focus();
            return;
          }
          editor.chain().focus().insertContent({ type: "image", attrs: { asset } }).run();
        });
        break;
      }
      case "embed":
        setEmbedDialog({
          current: editor.isActive("embed") ? embedOf(editor.getAttributes("embed")) : null,
        });
        break;
    }
  };

  return (
    <div className="flex flex-col rounded-md border border-border-strong bg-surface">
      <Toolbar label={t("richtext.toolbar", { label: props.label })} disabled={props.disabled}>
        {controls.map((control, index) => {
          const look = CONTROLS[control];
          return (
            <ToolbarToggle
              key={control}
              {...(control === "link" ? { ref: setLinkButton } : {})}
              label={t(look.key)}
              pressed={pressed[index]}
              disabled={props.disabled}
              onPress={() => {
                press(control);
              }}
            >
              <Icon icon={look.icon} name={look.name} />
            </ToolbarToggle>
          );
        })}
      </Toolbar>
      {language !== null && (
        <div className="flex flex-wrap items-center gap-2 border-b border-border-default px-2 py-1 text-sm">
          <label htmlFor={`${props.id}-language`}>{t("richtext.language")}</label>
          <input
            type="text"
            id={`${props.id}-language`}
            aria-describedby={`${props.id}-language-hint`}
            value={language}
            disabled={props.disabled}
            spellCheck={false}
            autoCapitalize="none"
            maxLength={32}
            placeholder={t("richtext.plainText")}
            className="h-7 w-36 rounded-sm border border-border-strong bg-surface px-2 font-mono"
            onChange={(event) => {
              const next = event.target.value.toLowerCase();
              if (next === "" || CODE_LANGUAGE.test(next)) {
                editor.commands.updateAttributes("codeBlock", { language: next || null });
              }
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter" || event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                editor.commands.focus();
              }
            }}
          />
          <span id={`${props.id}-language-hint`} className="text-muted">
            {t("richtext.languageHint")}
          </span>
        </div>
      )}
      <EditorContent editor={editor} />
      <LinkPopover
        id={`${props.id}-link`}
        open={linkOpen}
        anchor={linkButton}
        current={linkCurrent}
        linkTypes={profile.link_types}
        schemes={schemes}
        onAnswer={answer}
      />
      {controls.includes("embed") ? (
        <EmbedDialog
          id={`${props.id}-embed`}
          open={embedDialog !== null}
          current={embedDialog?.current ?? null}
          onAnswer={answerEmbed}
          finalFocus={() => editor.view.dom}
        />
      ) : null}
    </div>
  );
}
