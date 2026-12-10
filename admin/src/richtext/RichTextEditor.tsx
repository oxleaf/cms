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
  Heading2,
  Heading3,
  Image,
  Italic,
  Link,
  List,
  ListOrdered,
  TextQuote,
  type LucideIcon,
} from "lucide-react";
import { useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { t, type MessageKey } from "../i18n";
import { Icon } from "../ui/Icon";
import { Toolbar, ToolbarToggle } from "../ui/Toolbar";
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
  /** What an image node shows for its asset. */
  imageThumbnail?: ImageThumbnail;
}

const CONTROLS: Readonly<Record<ControlName, { key: MessageKey; icon: LucideIcon; name: string }>> =
  {
    bold: { key: "richtext.bold", icon: Bold, name: "bold" },
    italic: { key: "richtext.italic", icon: Italic, name: "italic" },
    heading2: { key: "richtext.heading2", icon: Heading2, name: "heading-2" },
    heading3: { key: "richtext.heading3", icon: Heading3, name: "heading-3" },
    bulletList: { key: "richtext.bulletList", icon: List, name: "list" },
    orderedList: { key: "richtext.orderedList", icon: ListOrdered, name: "list-ordered" },
    quote: { key: "richtext.quote", icon: TextQuote, name: "text-quote" },
    link: { key: "richtext.link", icon: Link, name: "link" },
    image: { key: "richtext.image", icon: Image, name: "image" },
  };

function isDocument(value: unknown): value is JSONContent {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Whether a control is on for the editor's selection. */
function isOn(editor: Editor, control: ControlName): boolean {
  if (control === "heading2") return editor.isActive("heading", { level: 2 });
  if (control === "heading3") return editor.isActive("heading", { level: 3 });
  if (control === "quote") return editor.isActive("blockquote");
  return editor.isActive(control);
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
      "min-h-32 px-3 py-2 text-base text-text outline-none [&_blockquote]:border-l-2 [&_blockquote]:border-border-strong [&_blockquote]:pl-3 [&_code]:rounded-sm [&_code]:bg-surface-sunken [&_code]:px-1 [&_code]:font-mono [&_code]:text-sm [&_h2]:text-xl [&_h2]:font-semibold [&_h3]:text-lg [&_h3]:font-semibold [&_hr]:my-3 [&_hr]:border-border-default [&_ol]:list-decimal [&_ol]:pl-6 [&_p]:my-1 [&_pre]:my-2 [&_pre]:rounded-md [&_pre]:bg-surface-sunken [&_pre]:p-2 [&_pre_code]:bg-transparent [&_pre_code]:p-0 [&_ul]:list-disc [&_ul]:pl-6",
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
  const pressed = useEditorState({
    editor,
    selector: ({ editor: state }) =>
      controls.map((control) => (state === null ? false : isOn(state, control))).join(","),
  });
  const on = (pressed ?? "").split(",");

  const override = useContext(LinkEditorContext);
  const [linkOpen, setLinkOpen] = useState(false);
  const [linkCurrent, setLinkCurrent] = useState<Record<string, unknown> | null>(null);
  const [linkButton, setLinkButton] = useState<HTMLButtonElement | null>(null);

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
      case "heading2":
        chain.toggleHeading({ level: 2 }).run();
        break;
      case "heading3":
        chain.toggleHeading({ level: 3 }).run();
        break;
      case "bulletList":
        chain.toggleBulletList().run();
        break;
      case "orderedList":
        chain.toggleOrderedList().run();
        break;
      case "quote":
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
              pressed={on[index] === "true"}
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
    </div>
  );
}
