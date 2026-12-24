import { useCallback, useEffect, useRef, useState } from "react";
import { useData } from "../data/context";
import { moveRefusal, slugClashes } from "../data/errors";
import { allowsChild, contentTypeOf, useSchema, siteOf } from "../data/schema";
import { useSessionStore } from "../data/session";
import { t } from "../i18n";
import { PICKER_SEARCH_DEBOUNCE_MS } from "../lib/timing";
import { Button } from "../ui/Button";
import { Combobox, type ComboboxOption } from "../ui/Combobox";
import { Dialog } from "../ui/Dialog";
import { Select } from "../ui/Select";
import { useToasts } from "../ui/Toast";
import { afterReadFailure, readFailure, runAction } from "./actions";
import { useAdminRouter } from "./adminRouter";
import { ReadFailureAlert } from "./ReadFailureAlert";

/** Where a moved leaf goes among its new siblings. */
export type Position = "first" | "last" | { before: string } | { after: string };

/** A leaf of the tree as the move dialog needs it. */
export interface TreeLeaf {
  leaf: string;
  title: string;
  content_type: string;
  path: string | null;
  parent: string | null;
  /** The list panel the leaf's children belong to; such a leaf is no parent in this tree. */
  children_panel?: string | null;
}

/** One URL that a move changes. */
interface UrlChange {
  site: string;
  leaf: string;
  from: string;
  to: string;
}

/** Whether a path is the `/_data` system node or below it. */
function isUnderData(path: string): boolean {
  return path === "/_data" || path.startsWith("/_data/");
}

/** What starts the dialog at the impact step: a drop onto a parent. */
export interface MoveStart {
  parent: TreeLeaf;
  position: Position;
}

/** The answer of `move_preview` for one parent and position: the changes, or why it failed. */
type Preview = { key: string; changes: readonly UrlChange[] } | { key: string; failure: unknown };

/**
 * The move dialog of a tree panel: choose the new parent and the position, see which URLs change,
 * then move. Invalid parents (the leaf, its descendants, parents whose type does not allow the
 * leaf's type) are never offered; the search also asks the server to leave out parents without a
 * document on a site where the leaf has one (`move_of`), which one site's search cannot see. Until `move_preview` answered with the changes, "Move" stays
 * disabled: a refusal shows its reason, a transient failure the load error with "Try again".
 */
export function MoveDialog({
  open,
  onClose,
  leaf,
  site,
  panel,
  candidates,
  start,
  onMoved,
}: {
  open: boolean;
  onClose: () => void;
  leaf: TreeLeaf;
  site: string;
  panel: string;
  /** The leaves the tree has loaded: the options before anything is typed. */
  candidates: readonly TreeLeaf[];
  start?: MoveStart | null;
  /** After the move: the moved leaf and its new parent. */
  onMoved: (leaf: string, parent: string) => void;
}) {
  const data = useData();
  const session = useSessionStore();
  const schema = useSchema();
  const toasts = useToasts();
  const router = useAdminRouter();
  const [parent, setParent] = useState<TreeLeaf | null>(start?.parent ?? null);
  const [position, setPosition] = useState<Position>(start?.position ?? "last");
  const [found, setFound] = useState<readonly TreeLeaf[] | null>(null);
  const [searching, setSearching] = useState(false);
  const [searchFailure, setSearchFailure] = useState<{ query: string; error: unknown } | null>(
    null,
  );
  const [preview, setPreview] = useState<Preview | null>(null);
  const [step, setStep] = useState<"choose" | "impact">(
    start === undefined || start === null ? "choose" : "impact",
  );
  const [busy, setBusy] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const searchSeq = useRef(0);
  const parentRef = useRef<HTMLInputElement>(null);
  const impactRef = useRef<HTMLDivElement>(null);

  useEffect(
    () => () => {
      if (timer.current !== null) clearTimeout(timer.current);
    },
    [],
  );

  const known = new Map<string, TreeLeaf>();
  for (const row of [...candidates, ...(found ?? [])]) known.set(row.leaf, row);

  const isDescendant = (row: TreeLeaf): boolean => {
    if (leaf.path !== null && row.path !== null && row.path.startsWith(`${leaf.path}/`)) {
      return true;
    }
    let current: TreeLeaf | undefined = row;
    const seen = new Set<string>();
    while (current !== undefined && current.parent !== null && !seen.has(current.leaf)) {
      seen.add(current.leaf);
      if (current.parent === leaf.leaf) return true;
      current = known.get(current.parent);
    }
    return false;
  };

  const mayParent = (row: TreeLeaf): boolean => {
    if (row.leaf === leaf.leaf || isDescendant(row)) return false;
    if (row.children_panel !== null && row.children_panel !== undefined) return false;
    if (schema === null) return false;
    const type = contentTypeOf(schema, row.content_type);
    const own = contentTypeOf(schema, leaf.content_type);
    if (type === null || own === null || !allowsChild(schema, type, leaf.content_type)) {
      return false;
    }
    // A non-routable leaf stays on its side of the tree: under `/_data`, or in the page tree.
    if (own.routable || leaf.path === null || row.path === null) return true;
    return isUnderData(row.path) === isUnderData(leaf.path);
  };

  const source = searchFailure !== null ? [] : (found ?? candidates);
  const options: ComboboxOption[] = source.filter(mayParent).map((row) => ({
    value: row.leaf,
    label: row.title === "" ? t("common.untitled") : row.title,
    detail: row.path ?? "",
  }));

  const runSearch = (query: string) => {
    const seq = ++searchSeq.current;
    setSearchFailure(null);
    setSearching(true);
    data
      .read("tree_list", { site, panel, q: query, per_page: 50, move_of: leaf.leaf })
      .then((page) => {
        if (seq !== searchSeq.current) return;
        setFound(page.items.filter((row) => row.matched !== false));
      })
      .catch((error: unknown) => {
        if (seq !== searchSeq.current) return;
        afterReadFailure(data, session, error);
        setFound(null);
        setSearchFailure({ query, error });
      })
      .finally(() => {
        if (seq === searchSeq.current) setSearching(false);
      });
  };
  const search = (text: string) => {
    if (timer.current !== null) clearTimeout(timer.current);
    // The text changed: the answer to an older search no longer counts.
    searchSeq.current += 1;
    setSearchFailure(null);
    const query = text.trim();
    if (query === "" || (parent !== null && query === parent.title)) {
      setSearching(false);
      if (query === "") setFound(null);
      return;
    }
    setSearching(true);
    timer.current = setTimeout(() => {
      runSearch(query);
    }, PICKER_SEARCH_DEBOUNCE_MS);
  };

  // The impact of the chosen parent and position, read as soon as both are known.
  const parentId = parent?.leaf ?? null;
  const positionKey = JSON.stringify(position);
  const previewKey = parentId === null ? null : `${parentId}|${positionKey}`;
  const current = preview !== null && preview.key === previewKey ? preview : null;
  const changes = current !== null && "changes" in current ? current.changes : null;
  // The error `MoveLeaf` would fail with: a `slug_taken` refusal has a UX text and its paths, and
  // the refusals of `moveRefusal` say why and what to do (UX 5.4).
  const clashes = current !== null && "failure" in current ? slugClashes(current.failure) : null;
  const refused = current !== null && "failure" in current ? moveRefusal(current.failure) : null;
  // Any other failure: a refusal shows its text, a transient failure offers "Try again" (11.1).
  const refusal = current !== null && "failure" in current ? readFailure(current.failure) : null;
  const readPreview = useCallback(
    (key: string, to: string, at: Position): Promise<Preview> =>
      data.read("move_preview", { leaf: leaf.leaf, parent: to, position: at }).then(
        (result): Preview => ({ key, changes: result.changes }),
        (failure: unknown): Preview => {
          afterReadFailure(data, session, failure);
          return { key, failure };
        },
      ),
    [data, session, leaf.leaf],
  );
  useEffect(() => {
    if (!open || parentId === null || previewKey === null) return undefined;
    let active = true;
    void readPreview(previewKey, parentId, JSON.parse(positionKey) as Position).then((next) => {
      if (active) setPreview(next);
    });
    return () => {
      active = false;
    };
  }, [open, parentId, positionKey, previewKey, readPreview]);
  /** "Try again": reads the impact of the chosen parent and position again. */
  const retry = () => {
    if (parentId === null || previewKey === null) return;
    setPreview(null);
    void readPreview(previewKey, parentId, position).then((next) => {
      // A preview of a parent or position chosen meanwhile is newer: it stays.
      setPreview((previous) => (previous === null || previous.key === next.key ? next : previous));
    });
  };

  useEffect(() => {
    if (step === "impact") impactRef.current?.focus();
  }, [step]);

  const move = async () => {
    if (parent === null || busy) return;
    setBusy(true);
    const result = await runAction({
      data,
      session,
      toasts,
      perform: () => data.dispatch("leaf_move", { leaf: leaf.leaf, parent: parent.leaf, position }),
    });
    setBusy(false);
    if (result === undefined) return;
    const title = leaf.title === "" ? t("common.untitled") : leaf.title;
    const text = t("move.done", { title, n: result.redirects_created }).trim();
    if (result.redirects_created > 0) {
      toasts.success(text, {
        label: t("move.viewRedirects"),
        onClick: () => {
          void router.navigate(`/admin/sites/${site}/redirects?origin=automatic`);
        },
      });
    } else {
      toasts.success(text);
    }
    onClose();
    onMoved(leaf.leaf, parent.leaf);
  };

  const hasImpact = changes !== null && changes.length > 0;
  const title = leaf.title === "" ? t("common.untitled") : leaf.title;
  const siteName = (handle: string): string =>
    (schema === null ? null : siteOf(schema, handle))?.site.name ?? handle;
  const selected: ComboboxOption | null =
    parent === null
      ? null
      : { value: parent.leaf, label: parent.title === "" ? t("common.untitled") : parent.title };
  const parentTitle =
    parent === null ? "" : parent.title === "" ? t("common.untitled") : parent.title;
  const explained =
    refused === null ? null : (
      <div role="alert" className="flex flex-col gap-1">
        <p className="text-sm text-danger">
          {refused.reason === "parent_not_enabled"
            ? t("move.parentNotEnabled", {
                parent: parentTitle,
                sites: refused.sites.map(siteName).join(", "),
              })
            : refused.reason === "parent_trashed"
              ? t("move.parentTrashed", { parent: refused.label ?? parentTitle })
              : refused.reason === "path_reserved"
                ? t("move.pathReserved")
                : t("move.pathTooLong")}
        </p>
        {"paths" in refused ? (
          <ul className="flex flex-col gap-1 text-sm text-text">
            {refused.paths.map((entry) => (
              <li key={`${entry.site}-${entry.path}`}>
                {siteName(entry.site)}: {entry.path}
              </li>
            ))}
          </ul>
        ) : null}
      </div>
    );
  const failure =
    refusal === null ? null : explained !== null ? (
      explained
    ) : clashes === null ? (
      <ReadFailureAlert failure={refusal} onRetry={retry} />
    ) : (
      <div role="alert" className="flex flex-col gap-1">
        <p className="text-sm text-danger">{t("validation.slug.taken")}</p>
        <ul className="flex flex-col gap-1 text-sm text-text">
          {clashes.map((clash) => (
            <li key={`${clash.site}-${clash.path}`}>
              {siteName(clash.site)}: {clash.path}
            </li>
          ))}
        </ul>
      </div>
    );

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={t("move.title", { title })}
    >
      {step === "choose" ? (
        <div className="flex flex-col gap-4">
          <Combobox
            label={t("move.parent")}
            options={options}
            value={selected}
            busy={searching}
            inputRef={parentRef}
            emptyText={
              searchFailure !== null ? (
                <ReadFailureAlert
                  failure={readFailure(searchFailure.error)}
                  onRetry={() => {
                    // The button goes away with the error: the focus returns to the field.
                    parentRef.current?.focus();
                    runSearch(searchFailure.query);
                  }}
                />
              ) : searching ? null : (
                t("move.noOptions")
              )
            }
            onInputValueChange={search}
            onValueChange={(option) => {
              setParent(option === null ? null : (known.get(option.value) ?? null));
            }}
          />
          <Select
            label={t("move.position")}
            value={typeof position === "string" ? position : "last"}
            options={[
              { value: "last", label: t("move.last") },
              { value: "first", label: t("move.first") },
            ]}
            onValueChange={(value) => {
              setPosition(value);
            }}
          />
          {failure}
          <div className="flex flex-wrap justify-end gap-2">
            <Button onClick={onClose}>{t("common.cancel")}</Button>
            <Button
              variant="primary"
              disabled={parent === null || changes === null}
              busy={busy}
              onClick={() => {
                if (hasImpact) setStep("impact");
                else void move();
              }}
            >
              {parent !== null && changes !== null && !hasImpact
                ? t("move.submit")
                : t("move.continue")}
            </Button>
          </div>
        </div>
      ) : (
        <div className="flex flex-col gap-4">
          <div ref={impactRef} tabIndex={-1} className="flex flex-col gap-2 outline-none">
            {hasImpact ? (
              <>
                <p className="text-base text-text">{t("move.impact")}</p>
                <ul className="flex flex-col gap-1 text-base text-text">
                  {changes.map((change) => (
                    <li key={`${change.site}-${change.leaf}-${change.from}`}>
                      {siteName(change.site)}: {change.from} → {change.to}
                    </li>
                  ))}
                </ul>
                <p className="text-sm text-muted">{t("move.redirectsNote")}</p>
              </>
            ) : (
              <p className="text-base text-text">
                {t("move.confirm", {
                  title,
                  parent:
                    parent === null || parent.title === "" ? t("common.untitled") : parent.title,
                })}
              </p>
            )}
          </div>
          {failure}
          <div className="flex flex-wrap justify-end gap-2">
            <Button
              variant="primary"
              busy={busy}
              disabled={changes === null}
              onClick={() => {
                void move();
              }}
            >
              {t("move.submit")}
            </Button>
            <Button
              onClick={() => {
                if (start === undefined || start === null) setStep("choose");
                else onClose();
              }}
            >
              {t("move.back")}
            </Button>
          </div>
        </div>
      )}
    </Dialog>
  );
}
