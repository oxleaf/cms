// The command palette: one keyboard entry point to find leaves and assets, open panels and screens,
// and run common actions. It is a chunk of its own, loaded when it first opens.

import {
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type RefObject,
} from "react";
import { addPlace, createUrl } from "../app/addPlace";
import {
  hasCapability,
  hasSiteCapability,
  mayInPanel,
  mayOpenTrash,
  viewablePanels,
} from "../app/access";
import { useAdminRouter } from "../app/adminRouter";
import type { OverlayProps } from "../app/Chrome";
import { useCurrentSite } from "../app/currentSite";
import { useSwitchSite } from "../app/Sidebar";
import { useSignOut } from "../app/UserMenu";
import { useData } from "../data/context";
import { createSearchController } from "../data/search";
import {
  contentTypeOf,
  panelSections,
  siteOf,
  useSchema,
  type SchemaDescription,
} from "../data/schema";
import { useSession } from "../data/session";
import { pickLabel, t, type Language, useLanguage } from "../i18n";
import { isShortcut } from "../lib/shortcuts";
import { Dialog } from "../ui/Dialog";
import { RadioGroup } from "../ui/RadioGroup";
import { StatusBadge, type Status } from "../ui/StatusBadge";
import {
  matches,
  moveActive,
  nonEmpty,
  type AssetHit,
  type GroupKey,
  type LeafHit,
  type PaletteGroup,
  type PaletteOption,
} from "./model";

type Scope = "site" | "all";

const CONTENT_LIMIT = 8;
const ASSET_LIMIT = 5;
const RECENT_LIMIT = 5;
const STATUSES: readonly string[] = ["draft", "published", "changed", "scheduled", "disabled"];

/** The results of one search: the leaves and assets, or the failure. */
type Remote =
  | { state: "idle" }
  | { state: "loading" }
  | { state: "done"; leaves: LeafHit[]; assets: AssetHit[] }
  | { state: "failed" };

const GROUP_LABELS: Readonly<Record<GroupKey, () => string>> = {
  recent: () => t("search.recent"),
  content: () => t("search.content"),
  assets: () => t("nav.assets"),
  panels: () => t("search.panels"),
  actions: () => t("search.actions"),
};

function leafHref(hit: LeafHit): string {
  return `/admin/sites/${hit.site}/leaves/${hit.leaf}`;
}

function leafOption(group: GroupKey, hit: LeafHit): PaletteOption {
  return { kind: "leaf", id: `${group}:${hit.site}:${hit.leaf}`, hit, href: leafHref(hit) };
}

/** The name of a site, by its handle. */
function siteName(schema: SchemaDescription | null, handle: string): string {
  if (schema === null) return handle;
  return siteOf(schema, handle)?.site.name ?? handle;
}

/** A content type's label in the admin language. */
function typeName(schema: SchemaDescription | null, handle: string, language: Language): string {
  if (schema === null) return handle;
  const type = contentTypeOf(schema, handle);
  return type === null ? handle : pickLabel(type.label, language);
}

/** Opens an admin URL in a new tab, as a link with `target="_blank"` does. */
function openInNewTab(href: string): void {
  const link = document.createElement("a");
  link.href = href;
  link.target = "_blank";
  link.rel = "noopener";
  document.body.append(link);
  link.click();
  link.remove();
}

/** The palette's dialog; it starts empty each time it opens. */
export default function Palette({ open, onClose, finalFocus, onShortcuts }: OverlayProps) {
  const inputRef = useRef<HTMLInputElement>(null);
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={t("nav.search")}
      titleHidden
      initialFocus={inputRef}
      finalFocus={finalFocus}
      size="lg"
    >
      <PaletteBody inputRef={inputRef} onClose={onClose} onShortcuts={onShortcuts} />
    </Dialog>
  );
}

/** The tree panels' "Add {child type}": the first child type of each panel's root, per site. */
interface TreeAdd {
  panel: string;
  type: string;
  root: string;
}

function PaletteBody({
  inputRef,
  onClose,
  onShortcuts,
}: {
  inputRef: RefObject<HTMLInputElement | null>;
  onClose: (navigating?: boolean) => void;
  onShortcuts: () => void;
}) {
  const data = useData();
  const schema = useSchema();
  const session = useSession();
  const router = useAdminRouter();
  const place = useCurrentSite();
  const language = useLanguage();
  const switchSite = useSwitchSite();
  const signOut = useSignOut();
  const baseId = useId();
  const [query, setQuery] = useState("");
  const [scope, setScope] = useState<Scope>("site");
  const [remote, setRemote] = useState<Remote>({ state: "idle" });
  const [recent, setRecent] = useState<LeafHit[]>([]);
  const [treeAdds, setTreeAdds] = useState<TreeAdd[]>([]);
  const [active, setActive] = useState(0);
  const site = place?.site.handle ?? null;
  // The query the search runs for, kept for a search again when the scope changes.
  const searched = useRef("");

  // The search of leaves and assets, debounced; a newer keystroke aborts the older request.
  const controller = useMemo(
    () =>
      createSearchController<{ leaves: LeafHit[]; assets: AssetHit[] }>({
        search: async (q, signal) => {
          const leafInput =
            scope === "site" && site !== null
              ? { q, site, per_page: CONTENT_LIMIT }
              : { q, per_page: CONTENT_LIMIT };
          const [leaves, assets] = await Promise.all([
            data.read("leaf_search", leafInput, { signal }),
            hasCapability(session, "assets.view")
              ? data.read("asset_list", { q, per_page: ASSET_LIMIT }, { signal })
              : Promise.resolve(null),
          ]);
          return {
            leaves: leaves.items.slice(0, CONTENT_LIMIT).map((item) => ({
              leaf: item.leaf,
              site: item.site,
              title: item.title,
              content_type: item.content_type,
              path: item.path,
              status: item.status,
            })),
            assets: (assets?.items ?? []).slice(0, ASSET_LIMIT).map((item) => ({
              id: item.id,
              filename: item.filename,
              folder: item.folder,
            })),
          };
        },
        onResults: (_q, results) => {
          setRemote({ state: "done", ...results });
          setActive(0);
        },
        onError: (_q, error) => {
          console.error(error);
          setRemote({ state: "failed" });
          setActive(0);
        },
      }),
    [data, session, site, scope],
  );
  // A new controller (another scope or site) searches the current query again.
  useEffect(() => {
    if (searched.current !== "") controller.input(searched.current);
    return () => {
      controller.dispose();
    };
  }, [controller]);

  // On opening: the recently opened leaves, read fresh (opening a leaf records it on the server),
  // with their summaries on their sites.
  useEffect(() => {
    let live = true;
    const load = async () => {
      const ctx = await data.read("session_get", {});
      const entries = ctx.ui_state.recent_leaves.slice(0, RECENT_LIMIT);
      const sites = [...new Set(entries.map((entry) => entry.site))];
      const answers = await Promise.all(
        sites.map(async (handle) => {
          const leaves = entries
            .filter((entry) => entry.site === handle)
            .map((entry) => entry.leaf);
          const out = await data.read("ref_summaries", { site: handle, leaves, assets: [] });
          return [handle, out.leaves] as const;
        }),
      );
      const bySite = new Map(answers);
      const hits: LeafHit[] = [];
      for (const entry of entries) {
        const summary = bySite.get(entry.site)?.[entry.leaf];
        if (summary === null || summary === undefined) continue;
        hits.push({
          leaf: summary.leaf,
          site: summary.site,
          title: summary.title,
          content_type: summary.content_type,
          path: summary.path,
          status: summary.status,
        });
      }
      if (live) setRecent(hits);
    };
    load().catch((error: unknown) => {
      console.error(error);
    });
    return () => {
      live = false;
    };
  }, [data]);

  // The tree panels' roots, for their "Add {child type}" action. Read once per site.
  const groupHandle = place?.group.handle ?? null;
  useEffect(() => {
    if (schema === null || groupHandle === null || site === null) return undefined;
    let live = true;
    const trees = panelSections(schema, groupHandle)
      .flatMap((section) => section.panels)
      .filter((panel) => panel.kind === "tree" && mayInPanel(session, site, panel.handle, "edit"));
    void Promise.all(
      trees.map(async (panel): Promise<TreeAdd | null> => {
        const props = await router
          .screenProps("panel", { site, panel: panel.handle }, ["root"])
          .catch(() => null);
        const root = (props?.["root"] as { item?: { leaf: string; content_type: string } } | null)
          ?.item;
        if (root === undefined) return null;
        const rootType = contentTypeOf(schema, root.content_type);
        const first = rootType?.children.find(
          (child) => contentTypeOf(schema, child)?.routable === rootType.routable,
        );
        return first === undefined ? null : { panel: panel.handle, type: first, root: root.leaf };
      }),
    ).then((adds) => {
      if (live) setTreeAdds(adds.filter((add): add is TreeAdd => add !== null));
    });
    return () => {
      live = false;
    };
  }, [schema, groupHandle, site, session, router]);

  const go = (href: string) => {
    onClose(true);
    void router.navigate(href);
  };

  const actions: PaletteOption[] = [];
  if (schema !== null && place !== null && site !== null && session !== null) {
    const list = actions;
    const seen = new Set<string>();
    // One action per `key`: by default its label, so "Add {type}" of two panels with one type is
    // offered once.
    const add = (id: string, label: string, run: () => void, key = label) => {
      if (seen.has(key)) return;
      seen.add(key);
      list.push({ kind: "action", id: `action:${id}`, label, run });
    };
    const viewable = new Set(viewablePanels(session, site));
    for (const panel of panelSections(schema, place.group.handle).flatMap((s) => s.panels)) {
      if (panel.kind !== "list" || panel.content_type === null) continue;
      if (!viewable.has(panel.handle) || !mayInPanel(session, site, panel.handle, "edit")) continue;
      const type = panel.content_type;
      add(`add-${panel.handle}`, t("list.add", { type: typeName(schema, type, language) }), () => {
        onClose(true);
        void router
          .screenProps("panel", { site, panel: panel.handle }, ["parent"])
          .then((props) => {
            const parent = addPlace(props?.["parent"]);
            void router.navigate(
              parent === null
                ? `/admin/sites/${site}/panels/${panel.handle}`
                : createUrl(site, type, parent),
            );
          });
      });
    }
    for (const tree of treeAdds) {
      if (!viewable.has(tree.panel)) continue;
      add(
        `add-${tree.panel}`,
        t("list.add", { type: typeName(schema, tree.type, language) }),
        () => {
          go(createUrl(site, tree.type, { leaf: tree.root }));
        },
      );
    }
    if (hasCapability(session, "assets.upload")) {
      add("upload", t("search.uploadAssets"), () => {
        go("/admin/assets");
      });
    }
    add("account", t("nav.account"), () => {
      go("/admin/account");
    });
    add("tokens", t("nav.tokens"), () => {
      go("/admin/account/tokens");
    });
    add("shortcuts", t("nav.shortcuts"), () => {
      onShortcuts();
    });
    // "Switch to {site}" per accessible site, one per site; a site name that more than one
    // accessible site has is named with its group, as "{group} – {site}".
    const accessible = new Set(session.access.sites.map((entry) => entry.site));
    const named = new Map<string, number>();
    for (const group of schema.site_groups) {
      for (const candidate of group.sites) {
        if (accessible.has(candidate.handle)) {
          named.set(candidate.name, (named.get(candidate.name) ?? 0) + 1);
        }
      }
    }
    for (const group of schema.site_groups) {
      for (const candidate of group.sites) {
        if (candidate.handle === site || !accessible.has(candidate.handle)) continue;
        const name =
          (named.get(candidate.name) ?? 0) > 1
            ? t("widget.scopes.site", { group: group.name, site: candidate.name })
            : candidate.name;
        const id = `switch-${candidate.handle}`;
        add(
          id,
          t("search.switchTo", { site: name }),
          () => {
            const navigating = switchSite(candidate.handle);
            onClose(navigating);
          },
          id,
        );
      }
    }
    add("sign-out", t("nav.signOut"), () => {
      onClose();
      void signOut();
    });
  }

  const panels: PaletteOption[] = [];
  if (schema !== null && session !== null && site !== null) {
    const sites = scope === "site" ? [site] : session.access.sites.map((entry) => entry.site);
    const list = panels;
    for (const handle of sites) {
      const where = siteOf(schema, handle);
      if (where === null) continue;
      const viewable = new Set(viewablePanels(session, handle));
      for (const panel of panelSections(schema, where.group.handle).flatMap((s) => s.panels)) {
        if (!viewable.has(panel.handle)) continue;
        list.push({
          kind: "panel",
          id: `panel:${handle}:${panel.handle}`,
          label: pickLabel(panel.label, language),
          site: scope === "all" ? where.site.name : null,
          href: `/admin/sites/${handle}/panels/${panel.handle}`,
        });
      }
      if (hasSiteCapability(session, handle, "redirects.view")) {
        list.push({
          kind: "panel",
          id: `panel:${handle}:redirects`,
          label: t("nav.redirects"),
          site: scope === "all" ? where.site.name : null,
          href: `/admin/sites/${handle}/redirects`,
        });
      }
    }
    const screens: [string, string, boolean][] = [
      ["assets", t("nav.assets"), hasCapability(session, "assets.view")],
      ["trash", t("nav.trash"), mayOpenTrash(session)],
      ["users", t("nav.users"), hasCapability(session, "users.manage")],
      ["audit", t("nav.audit"), hasCapability(session, "audit.view")],
    ];
    for (const [path, label, allowed] of screens) {
      if (allowed) {
        list.push({
          kind: "panel",
          id: `screen:${path}`,
          label,
          site: null,
          href: `/admin/${path}`,
        });
      }
    }
  }

  const trimmed = query.trim();
  const groups: PaletteGroup[] = nonEmpty(
    trimmed === ""
      ? [
          { key: "recent", options: recent.map((hit) => leafOption("recent", hit)) },
          { key: "actions", options: actions },
        ]
      : [
          {
            key: "content",
            options:
              remote.state === "done" ? remote.leaves.map((hit) => leafOption("content", hit)) : [],
          },
          {
            key: "assets",
            options:
              remote.state === "done"
                ? remote.assets.map((hit) => ({
                    kind: "asset" as const,
                    id: `asset:${hit.id}`,
                    hit,
                    href: `/admin/assets/${hit.id}`,
                  }))
                : [],
          },
          {
            key: "panels",
            options: panels.filter(
              (option) => option.kind === "panel" && matches(option.label, trimmed),
            ),
          },
          {
            key: "actions",
            options: actions.filter(
              (option) => option.kind === "action" && matches(option.label, trimmed),
            ),
          },
        ],
  );
  const flat = groups.flatMap((group) => group.options);
  const current = active >= 0 && active < flat.length ? flat[active] : undefined;
  const optionId = (option: PaletteOption) => `${baseId}-${option.id}`;
  const busy = trimmed !== "" && remote.state === "loading";
  const nothing = trimmed !== "" && remote.state === "done" && flat.length === 0;

  // The active option stays in view while the arrows move it.
  useEffect(() => {
    if (current === undefined) return;
    document.getElementById(optionId(current))?.scrollIntoView({ block: "nearest" });
  });

  const runOption = (option: PaletteOption) => {
    if (option.kind === "action") option.run();
    else go(option.href);
  };

  const onInput = (next: string) => {
    setQuery(next);
    setActive(0);
    searched.current = next.trim();
    if (next.trim() === "") {
      controller.dispose();
      setRemote({ state: "idle" });
      return;
    }
    setRemote({ state: "loading" });
    controller.input(next.trim());
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      setActive(moveActive(active, event.key === "ArrowDown" ? 1 : -1, flat.length));
      return;
    }
    if (event.key !== "Enter" || current === undefined) return;
    if (isShortcut(event.nativeEvent, "enter")) {
      event.preventDefault();
      if (current.kind === "leaf" || current.kind === "asset") openInNewTab(current.href);
      return;
    }
    if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    event.preventDefault();
    runOption(current);
  };

  const label = t("search.label");
  return (
    <div className="flex flex-col gap-3">
      <label htmlFor={`${baseId}-input`} className="sr-only">
        {label}
      </label>
      <input
        ref={inputRef}
        id={`${baseId}-input`}
        type="text"
        role="combobox"
        aria-expanded="true"
        aria-controls={`${baseId}-list`}
        aria-autocomplete="list"
        aria-activedescendant={current === undefined ? undefined : optionId(current)}
        autoComplete="off"
        spellCheck={false}
        value={query}
        placeholder={label}
        onChange={(event) => {
          onInput(event.target.value);
        }}
        onKeyDown={onKeyDown}
        className="h-10 w-full rounded-md border border-border-strong bg-surface px-3 text-base text-text placeholder:text-muted"
      />
      <RadioGroup
        label={t("search.scope")}
        value={scope}
        options={[
          { value: "site", label: t("search.thisSite") },
          { value: "all", label: t("search.allSites") },
        ]}
        onValueChange={(next) => {
          setScope(next);
          if (trimmed !== "") setRemote({ state: "loading" });
          inputRef.current?.focus();
        }}
      />
      <div
        id={`${baseId}-list`}
        role="listbox"
        aria-label={label}
        aria-busy={busy ? true : undefined}
        className="flex max-h-[60vh] min-h-24 flex-col gap-2 overflow-y-auto"
      >
        {groups.map((group) => {
          const headingId = `${baseId}-group-${group.key}`;
          return (
            <div key={group.key} role="group" aria-labelledby={headingId} className="flex flex-col">
              <div
                id={headingId}
                aria-hidden="true"
                className="px-2 py-1 text-xs font-medium text-muted"
              >
                {GROUP_LABELS[group.key]()}
              </div>
              {group.options.map((option) => (
                <Option
                  key={option.id}
                  id={optionId(option)}
                  option={option}
                  active={option === current}
                  schema={schema}
                  language={language}
                  onPointer={() => {
                    setActive(flat.indexOf(option));
                  }}
                  onChoose={() => {
                    runOption(option);
                  }}
                />
              ))}
            </div>
          );
        })}
      </div>
      {remote.state === "failed" ? (
        <p role="alert" className="text-base text-danger">
          {t("search.unavailable")}
        </p>
      ) : null}
      {nothing ? (
        <p role="status" className="text-base text-muted">
          {t("search.noResults", { query: trimmed })}
        </p>
      ) : null}
    </div>
  );
}

/** One option of the listbox; the pointer makes it active, a click chooses it. */
function Option({
  id,
  option,
  active,
  schema,
  language,
  onPointer,
  onChoose,
}: {
  id: string;
  option: PaletteOption;
  active: boolean;
  schema: SchemaDescription | null;
  language: Language;
  onPointer: () => void;
  onChoose: () => void;
}) {
  let main: string;
  let meta = null;
  switch (option.kind) {
    case "leaf": {
      const { hit } = option;
      main = hit.title === "" ? t("common.untitled") : hit.title;
      meta = (
        <>
          <span>{typeName(schema, hit.content_type, language)}</span>
          {hit.path === null ? null : <span>{hit.path}</span>}
          {STATUSES.includes(hit.status) ? <StatusBadge status={hit.status as Status} /> : null}
          <span>{siteName(schema, hit.site)}</span>
        </>
      );
      break;
    }
    case "asset":
      main = option.hit.filename;
      meta = option.hit.folder === "" ? null : <span>{option.hit.folder}</span>;
      break;
    case "panel":
      main = option.label;
      meta = option.site === null ? null : <span>{option.site}</span>;
      break;
    case "action":
      main = option.label;
      break;
  }
  return (
    <div
      id={id}
      role="option"
      aria-selected={active}
      onPointerMove={onPointer}
      onMouseDown={(event) => {
        // Focus stays in the input.
        event.preventDefault();
      }}
      onClick={onChoose}
      className="flex cursor-default items-center gap-3 rounded-md px-2 py-1.5 text-base text-text aria-selected:bg-accent-subtle"
    >
      <span className="min-w-0 flex-1 truncate">{main}</span>
      {meta === null ? null : (
        <span className="flex shrink-0 items-center gap-3 text-sm text-muted">{meta}</span>
      )}
    </div>
  );
}
