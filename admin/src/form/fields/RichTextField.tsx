import { useFieldValue, useRenderProbe } from "../Field";
import { richTextPlain } from "../blocks/summary";
import type { FieldProps } from "../registry";

/**
 * Rich text: the document's text, read only, until the editor loads. The form value stays the
 * loaded document, so a save of other fields sends it back unchanged.
 */
export function RichTextField(props: FieldProps) {
  useRenderProbe(props.name, "RichTextField");
  const { value } = useFieldValue(props);
  const paragraphs = richTextPlain(value).split("\n");
  return (
    <div
      id={props.id}
      tabIndex={-1}
      className="flex flex-col gap-2 rounded-md border border-border-default px-3 py-2 text-base text-text"
    >
      {paragraphs.map((text, index) => (
        // Paragraphs have no identity of their own; their order is their identity.
        <p key={`${String(index)}-${text}`}>{text}</p>
      ))}
    </div>
  );
}
