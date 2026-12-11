// The link editor of a link field and of rich text's "Link" popover: a radio group "Link type"
// and the input of the selected type. Switching the type keeps the other types' inputs until the
// editor unmounts; only the selected type's link is written.

import { useMemo, useRef, useState } from "react";
import { useSchema } from "../../data/schema";
import { t, tMessage } from "../../i18n";
import { equal } from "../../lib/equal";
import { Button } from "../../ui/Button";
import { Checkbox } from "../../ui/Checkbox";
import { RadioGroup } from "../../ui/RadioGroup";
import { useFormContext } from "../Field";
import { INPUT } from "../fields/styles";
import { useFormState } from "../model";
import { linkTargetProblem } from "../validation/richtext";
import { LeafRow } from "./LeafRow";
import { RelationPicker, type PickedLeaf } from "./RelationPicker";

export type LinkType = "page" | "url" | "email" | "phone";

const TYPES: readonly LinkType[] = ["page", "url", "email", "phone"];

/** A link as a field stores it, or as a `link` mark's attributes (without `text`). */
export type LinkValue = Record<string, unknown> & { type: LinkType };

interface Drafts {
  leaf: string | null;
  url: string;
  new_tab: boolean;
  email: string;
  phone: string;
  text: string;
}

function draftsOf(value: unknown): Drafts {
  const link =
    typeof value === "object" && value !== null ? (value as Record<string, unknown>) : {};
  const text = (member: string): string => {
    const raw = link[member];
    return typeof raw === "string" ? raw : "";
  };
  return {
    leaf: link["type"] === "page" && typeof link["leaf"] === "string" ? link["leaf"] : null,
    url: link["type"] === "url" ? text("url") : "",
    new_tab: link["type"] === "url" && link["new_tab"] === true,
    email: link["type"] === "email" ? text("email") : "",
    phone: link["type"] === "phone" ? text("phone") : "",
    text: text("text"),
  };
}

/** The link of `type` from the drafts, or `null` when its target is empty. */
export function composeLink(type: LinkType, drafts: Drafts, withText: boolean): LinkValue | null {
  const text = withText ? { text: drafts.text === "" ? null : drafts.text } : {};
  if (type === "page") return drafts.leaf === null ? null : { type, leaf: drafts.leaf, ...text };
  if (type === "url") {
    return drafts.url.trim() === ""
      ? null
      : { type, url: drafts.url, new_tab: drafts.new_tab, ...text };
  }
  if (type === "email") {
    return drafts.email.trim() === "" ? null : { type, email: drafts.email, ...text };
  }
  return drafts.phone.trim() === "" ? null : { type, phone: drafts.phone, ...text };
}

export interface LinkEditorProps {
  /** The id of the editor's wrapper; the inputs' ids derive from it. */
  id: string;
  /** The link types the field allows, in their order. */
  types: readonly string[];
  value: unknown;
  onChange: (link: LinkValue | null) => void;
  /** A link field has "Link text"; a `link` mark has none. */
  withText: boolean;
  disabled?: boolean;
  onBlur?: () => void;
  /** Wiring of the selected type's input: the field's problems. */
  describedBy?: string;
  invalid?: boolean;
  /** Shows the selected target's problem below its input after it lost focus (the popover). */
  ownProblems?: boolean;
  /** Shows the selected target's problem now (an attempt to apply). */
  revealProblems?: boolean;
}

/** The link editor. */
export function LinkEditor({
  id,
  types,
  value,
  onChange,
  withText,
  disabled = false,
  onBlur,
  describedBy,
  invalid,
  ownProblems = false,
  revealProblems = false,
}: LinkEditorProps) {
  const schema = useSchema();
  const { form } = useFormContext();
  // The page row reads the reference store, which a lookup can fill after this renders.
  useFormState(form, (state) => state.refsVersion);
  const allowed = useMemo(() => TYPES.filter((type) => types.includes(type)), [types]);
  const initialType = (): LinkType => {
    const current =
      typeof value === "object" && value !== null
        ? (value as Record<string, unknown>)["type"]
        : undefined;
    return allowed.find((type) => type === current) ?? allowed[0] ?? "url";
  };
  const [type, setType] = useState<LinkType>(initialType);
  const [drafts, setDrafts] = useState<Drafts>(() => draftsOf(value));
  const [blurred, setBlurred] = useState(false);
  const [picking, setPicking] = useState(false);
  // The value the inputs reflect: what the editor wrote last, or what came from outside.
  const [reflected, setReflected] = useState<unknown>(value);
  const pickButton = useRef<HTMLButtonElement>(null);

  // A value replaced from outside (a restore, a newer version) resets the inputs.
  if (value !== reflected && !equal(value, reflected)) {
    setReflected(value);
    setDrafts(draftsOf(value));
    const current =
      typeof value === "object" && value !== null
        ? (value as Record<string, unknown>)["type"]
        : undefined;
    const next = allowed.find((candidate) => candidate === current);
    if (next !== undefined) setType(next);
  }

  const emit = (nextType: LinkType, nextDrafts: Drafts) => {
    const link = composeLink(nextType, nextDrafts, withText);
    setReflected(link);
    onChange(link);
  };

  const change = (patch: Partial<Drafts>) => {
    const next = { ...drafts, ...patch };
    setDrafts(next);
    emit(type, next);
  };

  const leave = () => {
    setBlurred(true);
    onBlur?.();
  };

  const routable = (schema?.schema.content_types ?? [])
    .filter((candidate) => candidate.routable)
    .map((candidate) => candidate.handle);

  const link = composeLink(type, drafts, false);
  const problemKey =
    ownProblems && (blurred || revealProblems) && link !== null
      ? linkTargetProblem(link, schema?.schema.rich_text?.url_schemes ?? ["http", "https"])
      : null;
  const problemId = `${id}-problem`;
  const targetProps = {
    disabled,
    onBlur: leave,
    "aria-describedby":
      [describedBy, problemKey === null ? null : problemId].filter(Boolean).join(" ") || undefined,
    "aria-invalid": invalid === true || problemKey !== null ? true : undefined,
    className: INPUT,
  };

  const pick = (rows: readonly PickedLeaf[]) => {
    const row = rows[0];
    if (row === undefined) return;
    form.addRefs({ leaves: { [row.leaf]: row } });
    change({ leaf: row.leaf });
  };

  const summary = drafts.leaf === null ? undefined : form.refs.leaves.get(drafts.leaf);

  return (
    <div id={id} tabIndex={-1} className="flex flex-col gap-3">
      <RadioGroup
        label={t("link.typeLabel")}
        value={type}
        disabled={disabled}
        options={allowed.map((option) => ({ value: option, label: t(`link.type.${option}`) }))}
        onValueChange={(next) => {
          setType(next);
          emit(next, drafts);
        }}
      />
      {type === "page" ? (
        drafts.leaf === null ? (
          <div>
            <Button
              ref={pickButton}
              disabled={disabled}
              onClick={() => {
                setPicking(true);
              }}
              onBlur={leave}
            >
              {t("link.choosePage")}
            </Button>
          </div>
        ) : (
          <div className="flex items-center gap-2 rounded-md border border-border-default px-3 py-2">
            <LeafRow
              id={drafts.leaf}
              summary={summary}
              schema={form.schema}
              site={form.site}
              showType={false}
            >
              {disabled ? null : (
                <>
                  <Button
                    ref={pickButton}
                    variant="ghost"
                    onClick={() => {
                      setPicking(true);
                    }}
                  >
                    {t("relation.change")}
                  </Button>
                  <Button
                    variant="ghost"
                    onClick={() => {
                      change({ leaf: null });
                    }}
                  >
                    {t("blocks.remove")}
                  </Button>
                </>
              )}
            </LeafRow>
          </div>
        )
      ) : null}
      {type === "url" ? (
        <div className="flex flex-col gap-2">
          <div className="flex flex-col gap-1">
            <label htmlFor={`${id}-url`} className="text-base font-medium text-text">
              {t("link.url")}
            </label>
            <input
              id={`${id}-url`}
              type="url"
              value={drafts.url}
              onChange={(event) => {
                change({ url: event.target.value });
              }}
              {...targetProps}
            />
          </div>
          <Checkbox
            checked={drafts.new_tab}
            disabled={disabled}
            onCheckedChange={(checked) => {
              change({ new_tab: checked });
            }}
          >
            {t("link.newTab")}
          </Checkbox>
        </div>
      ) : null}
      {type === "email" ? (
        <div className="flex flex-col gap-1">
          <label htmlFor={`${id}-email`} className="text-base font-medium text-text">
            {t("link.email")}
          </label>
          <input
            id={`${id}-email`}
            type="email"
            value={drafts.email}
            onChange={(event) => {
              change({ email: event.target.value });
            }}
            {...targetProps}
          />
        </div>
      ) : null}
      {type === "phone" ? (
        <div className="flex flex-col gap-1">
          <label htmlFor={`${id}-phone`} className="text-base font-medium text-text">
            {t("link.phone")}
          </label>
          <input
            id={`${id}-phone`}
            type="tel"
            value={drafts.phone}
            onChange={(event) => {
              change({ phone: event.target.value });
            }}
            {...targetProps}
          />
        </div>
      ) : null}
      {problemKey === null ? null : (
        <p id={problemId} className="text-sm text-danger">
          {tMessage(problemKey)}
        </p>
      )}
      {withText ? (
        <div className="flex flex-col gap-1">
          <label htmlFor={`${id}-text`} className="text-base font-medium text-text">
            {t("link.text")}
          </label>
          <input
            id={`${id}-text`}
            type="text"
            value={drafts.text}
            disabled={disabled}
            onChange={(event) => {
              change({ text: event.target.value });
            }}
            onBlur={leave}
            className={INPUT}
          />
        </div>
      ) : null}
      <RelationPicker
        open={picking}
        onClose={() => {
          setPicking(false);
        }}
        title={t("link.choosePage")}
        site={form.site}
        contentTypes={routable}
        multiple={false}
        selected={drafts.leaf === null ? [] : [drafts.leaf]}
        self={form.leaf}
        capacity={null}
        onPick={pick}
        finalFocus={() => pickButton.current}
      />
    </div>
  );
}
