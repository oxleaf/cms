// The body of a leaf form: the "* Required" legend, the error summary and the fields, on the
// content type's tabs when it has them.

import {
  memo,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type MouseEvent,
  type ReactNode,
} from "react";
import { contentTypeOf, type FieldDescription } from "../data/schema";
import { pickLabel, t, tMessage, useLanguage } from "../i18n";
import { Tabs } from "../ui/Tabs";
import { argsOf, controlId, Field, FormContext, type FormContextValue } from "./Field";
import { isVisible, summaryProblems, useFormState, type FormState, type LeafForm } from "./model";
import { formatFieldPath, isSlugPath, toFormName } from "./paths";
import { SLUG_PATH, type FieldPath, type Problem } from "./types";
import { pathLabels } from "./validation/labels";

/** The handle of the tab "Content" that a slot adds to a content type without tabs. */
const CONTENT_TAB = "content";

/** The tab a field path lies on: the tab of its top-level field. */
function tabOf(fields: readonly FieldDescription[], path: FieldPath): string | null {
  const first = path[0];
  if (first === undefined || !("field" in first)) return null;
  return fields.find((field) => field.handle === first.field)?.tab ?? null;
}

/** The number of visible problems on each tab, as one comparable string `tab:n,…`. */
function tabCounts(state: FormState, fields: readonly FieldDescription[]): string {
  const counts = new Map<string, number>();
  for (const problem of state.problems) {
    if (!isVisible(state, problem)) continue;
    const tab = tabOf(fields, problem.path);
    if (tab !== null) counts.set(tab, (counts.get(tab) ?? 0) + 1);
  }
  return [...counts.entries()].map(([tab, n]) => `${tab}:${String(n)}`).join(",");
}

/**
 * The error summary: the visible problems of the attempted action as links to their fields. It
 * takes focus when an attempt fails and disappears when nothing is left.
 */
function ErrorSummary({
  form,
  title,
  onOpen,
  idPrefix,
}: {
  form: LeafForm;
  title: string;
  onOpen: (path: FieldPath) => void;
  idPrefix: string;
}) {
  const language = useLanguage();
  const headingId = useId();
  const action = useFormState(form, (state) => state.summary);
  const focus = useFormState(form, (state) => state.summaryFocus);
  const key = useFormState(form, (state) =>
    summaryProblems(state)
      .map(
        (problem) =>
          `${formatFieldPath(problem.path)}|${problem.key}|${JSON.stringify(problem.args)}`,
      )
      .join("\u0000"),
  );
  const ref = useRef<HTMLDivElement>(null);
  const problems = useMemo(() => (key === "" ? [] : summaryProblems(form.getState())), [key, form]);
  useEffect(() => {
    if (focus > 0) ref.current?.focus();
  }, [focus]);
  if (action === null || problems.length === 0) return null;
  const heading =
    action === "publish"
      ? t("validation.summaryPublish", { n: problems.length })
      : t("validation.summary", { n: problems.length });
  const entry = (problem: Problem) => {
    const message = tMessage(problem.key, argsOf(problem, form.schema));
    const resolves = isSlugPath(problem.path) || toFormName(problem.path, form.values) !== null;
    const labels = isSlugPath(problem.path)
      ? [t("leaf.slug")]
      : pathLabels(problem.path, form.schema, form.contentType, language, form.values.fields);
    const text = resolves ? `${labels.join(" › ")}: ${message}` : `${title}: ${message}`;
    return { text, resolves };
  };
  return (
    <div
      ref={ref}
      tabIndex={-1}
      role="region"
      aria-labelledby={headingId}
      className="flex flex-col gap-2 rounded-lg border border-danger bg-danger-subtle p-3 text-base text-text"
    >
      <h2 id={headingId} className="text-base font-semibold text-danger">
        {heading}
      </h2>
      <ul className="flex flex-col gap-1">
        {problems.map((problem) => {
          const { text, resolves } = entry(problem);
          const id = controlId(isSlugPath(problem.path) ? SLUG_PATH : problem.path, idPrefix);
          return (
            <li key={`${formatFieldPath(problem.path)}|${problem.key}`}>
              {resolves ? (
                <a
                  href={`#${id}`}
                  className="text-danger underline"
                  onClick={(event: MouseEvent) => {
                    event.preventDefault();
                    onOpen(problem.path);
                  }}
                >
                  {text}
                </a>
              ) : (
                <span>{text}</span>
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}

/** The fields of one tab or of the whole form. */
const FieldList = memo(function FieldList({ fields }: { fields: readonly FieldDescription[] }) {
  // Behind `memo`, a language switch reaches this list only through its own subscription
  // (admin-architecture.md 9.5).
  useLanguage();
  return (
    <div className="flex flex-col gap-6">
      {fields.map((field) => (
        <Field
          key={field.handle}
          field={field}
          name={`fields.${field.handle}`}
          path={[{ field: field.handle }]}
        />
      ))}
    </div>
  );
});

export interface LeafFormViewProps extends Omit<FormContextValue, "form"> {
  form: LeafForm;
  /** The selected tab; the first when absent or unknown. */
  tab?: string | null;
  onTabChange?: (tab: string) => void;
  /** The summary opens the slug, which lies outside this form: its place must show it. */
  onRevealSlug?: () => void;
  /**
   * Tabs after the content type's own: the leaf slots. Without own tabs a first tab "Content" holds
   * the whole form.
   */
  slots?: readonly { value: string; label: string; panel: ReactNode }[];
  /** The form's title, for problems whose path names no field. */
  title: string;
}

/** The body of a leaf form. */
export function LeafFormView({
  form,
  tab,
  onTabChange,
  onRevealSlug,
  slots = [],
  title,
  readOnly,
  editShared,
  groupName,
  leaf,
  idPrefix = "",
  follow = null,
}: LeafFormViewProps) {
  const language = useLanguage();
  const type = contentTypeOf(form.schema, form.contentType);
  const fields = useMemo(() => type?.fields ?? [], [type]);
  const ownTabs = type?.tabs ?? [];
  // A content type without tabs gets the tab "Content" when a slot adds a tab.
  const tabs =
    ownTabs.length === 0 && slots.length > 0 ? [{ handle: CONTENT_TAB, label: null }] : ownTabs;
  const handles = [
    ...tabs.map((candidate) => candidate.handle),
    ...slots.map((slot) => slot.value),
  ];
  const [ownTab, setOwnTab] = useState<string | null>(null);
  const selected = handles.find((handle) => handle === (tab ?? ownTab)) ?? handles[0] ?? null;
  const counts = useFormState(form, (state) => tabCounts(state, fields));
  const pendingFocus = useRef<FieldPath | null>(null);
  const [, setFocusRequest] = useState(0);
  const contextValue = useMemo<FormContextValue>(
    () => ({ form, readOnly, editShared, groupName, leaf, idPrefix, follow }),
    [form, readOnly, editShared, groupName, leaf, idPrefix, follow],
  );

  const select = (next: string) => {
    setOwnTab(next);
    onTabChange?.(next);
  };

  // A field opened from the summary takes focus once its tab shows it and its collapsed blocks
  // and items have expanded, which can take a few frames. When it does not show in time the
  // request lapses, so a later render does not move focus there.
  useEffect(() => {
    const path = pendingFocus.current;
    if (path === null) return undefined;
    let frames = 0;
    let handle = 0;
    const attempt = () => {
      if (pendingFocus.current !== path) return;
      const element = document.getElementById(controlId(path, idPrefix));
      if (element !== null) {
        pendingFocus.current = null;
        element.scrollIntoView({ block: "center" });
        element.focus();
        return;
      }
      frames += 1;
      if (frames < 120) handle = requestAnimationFrame(attempt);
      else pendingFocus.current = null;
    };
    attempt();
    return () => {
      cancelAnimationFrame(handle);
    };
  });

  const open = (path: FieldPath) => {
    const target = ownTabs.length === 0 && tabs.length > 0 ? CONTENT_TAB : tabOf(fields, path);
    if (target !== null && target !== selected) select(target);
    form.revealPath(path);
    if (isSlugPath(path)) onRevealSlug?.();
    pendingFocus.current = isSlugPath(path) ? SLUG_PATH : path;
    setFocusRequest((n) => n + 1);
  };

  const legend = fields.some((field) => field.required) ? (
    <p className="shrink-0 text-sm text-muted">{t("form.requiredLegend")}</p>
  ) : null;
  const countOf = (handle: string): number => {
    const found = counts.split(",").find((part) => part.startsWith(`${handle}:`));
    return found === undefined ? 0 : Number(found.slice(handle.length + 1));
  };

  return (
    <FormContext.Provider value={contextValue}>
      <div className="flex flex-col gap-4">
        <ErrorSummary form={form} title={title} onOpen={open} idPrefix={idPrefix} />
        {tabs.length === 0 ? legend : null}
        {tabs.length === 0 || selected === null ? (
          <FieldList fields={fields} />
        ) : (
          <Tabs
            label={t("leaf.sections")}
            // The row of tabs brings its own room above it.
            className="first:-mt-4"
            aside={legend}
            value={selected}
            onValueChange={select}
            tabs={[
              ...tabs.map((candidate) => {
                if (candidate.label === null) {
                  return {
                    value: candidate.handle,
                    label: t("resource.slot.contentTab"),
                    panel: <FieldList fields={fields} />,
                  };
                }
                const label = pickLabel(candidate.label, language);
                const n = countOf(candidate.handle);
                return {
                  value: candidate.handle,
                  label,
                  ...(n === 0 ? {} : { name: t("leaf.tabProblems", { tab: label, n }), badge: n }),
                  panel: (
                    <FieldList fields={fields.filter((field) => field.tab === candidate.handle)} />
                  ),
                };
              }),
              ...slots,
            ]}
          />
        )}
      </div>
    </FormContext.Provider>
  );
}
