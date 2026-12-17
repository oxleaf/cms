import { clsx } from "clsx";
import { ActionBar, ScreenToolbar } from "../app/ActionBar";
import { ChevronDown, ChevronRight, Ellipsis, FileText, House, Plus } from "lucide-react";
import {
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { mayInPanel } from "../app/access";
import { useAdminRouter } from "../app/adminRouter";
import { useCurrentSite } from "../app/currentSite";
import { DeleteLeafDialog } from "../app/DeleteLeafDialog";
import { MoveDialog, type MoveStart, type Position, type TreeLeaf } from "../app/MoveDialog";
import { searchOf } from "../app/panelQuery";
import { MORE, appendPage, nextPage, remaining, type Level as TreeLevel } from "../app/treeLevels";
import { ScreenHeading } from "../app/ScreenHeading";
import { runAction } from "../app/actions";
import type { ViewProps } from "../app/views";
import { DataContext } from "../data/context";
import { contentTypeOf, panelOf, useSchema } from "../data/schema";
import { useSession, useSessionStore } from "../data/session";
import { pickLabel, t, useLanguage } from "../i18n";
import { PICKER_SEARCH_DEBOUNCE_MS } from "../lib/timing";
import { Button } from "../ui/Button";
import { Icon } from "../ui/Icon";
import { Menu, type MenuItem } from "../ui/Menu";
import { SearchInput } from "../ui/SearchInput";
import { StatusBadge, type Status } from "../ui/StatusBadge";
import { useToasts } from "../ui/Toast";
import { Tree, type TreeNode } from "../ui/Tree";
import { Link } from "../ui/Link";

/**
 * The hairlines that join an item to its ancestors: one under the chevron of each ancestor level,
 * across the full height of the row.
 */
function IndentGuides({ level }: { level: number }) {
  return Array.from({ length: level - 1 }, (_, index) => (
    <span
      key={index}
      aria-hidden="true"
      className="absolute inset-y-0 w-px bg-border-default"
      style={{ left: `${String(index * 20 + 22)}px` }}
    />
  ));
}

/** One row of `tree_list`. */
interface TreeRow extends TreeLeaf {
  status: Status;
  has_children: boolean;
  matched?: boolean | null;
}

interface Page<T> {
  items: readonly T[];
  total: number;
}

interface RootProp {
  item: TreeRow | null;
  children: Page<TreeRow> | null;
}

/** One loaded level of this tree. */
type Level = TreeLevel<TreeRow>;

/** The stored expand state of a tree panel; `null` when nothing is stored. */
function readExpanded(key: string): string[] | null {
  try {
    const stored = window.localStorage.getItem(key);
    if (stored === null) return null;
    const parsed: unknown = JSON.parse(stored);
    return Array.isArray(parsed)
      ? parsed.filter((id): id is string => typeof id === "string")
      : null;
  } catch {
    return null;
  }
}

function writeExpanded(key: string, ids: ReadonlySet<string>): void {
  try {
    window.localStorage.setItem(key, JSON.stringify([...ids]));
  } catch {
    // Storage is unavailable: the expand state lasts as long as the screen.
  }
}

type DropPosition = "before" | "after" | "inside";

interface Drag {
  leaf: string;
  target: string | null;
  position: DropPosition;
  valid: boolean;
  /** Where the drop indicator sits, relative to the tree's box. */
  indicator: { top: number; height: number } | null;
}

const NO_ROOT: RootProp = { item: null, children: null };

/** Whether a row shows an expand control: it has children, and they belong to this tree. */
function hasChildren(row: TreeRow): boolean {
  return row.has_children && (row.children_panel === null || row.children_panel === undefined);
}

/** The loaded levels that come with a `root`: the root's children. */
function initialCache(root: RootProp, searching: boolean): ReadonlyMap<string, Level> {
  if (searching || root.item === null) return new Map();
  const items = root.children?.items ?? [];
  return new Map([[root.item.leaf, { items, total: root.children?.total ?? items.length }]]);
}

/** The view `panel.tree`: a subtree of the group's leaf tree, browsed and reorganised. */
export default function View({ props }: ViewProps) {
  const router = useAdminRouter();
  const screen = router.useScreen();
  const schema = useSchema();
  const session = useSession();
  const sessionStore = useSessionStore();
  const language = useLanguage();
  const place = useCurrentSite();
  const data = useContext(DataContext);
  const toasts = useToasts();
  const site = screen.params["site"] ?? "";
  const handle = screen.params["panel"] ?? "";
  const group = place?.group.handle ?? "";
  const panel = schema === null ? null : panelOf(schema, group, handle);
  const panelName = panel === null ? "" : pickLabel(panel.label, language);
  const root = useMemo(() => (props["root"] ?? NO_ROOT) as RootProp, [props]);
  const rootRow = root.item;
  const query = screen.query;
  const q = query["q"] ?? "";
  const searching = q !== "";
  const storageKey = `oxleaf.tree.${group}.${handle}`;

  const [expanded, setExpanded] = useState<ReadonlySet<string>>(() => {
    const stored = readExpanded(storageKey);
    return new Set(stored ?? (rootRow === null ? [] : [rootRow.leaf]));
  });
  // The loaded levels belong to the `root` they were loaded under: a new `root` (after a load or
  // an action) replaces them, and the other expanded items load again.
  const [cacheState, setCacheState] = useState(() => ({
    root,
    map: initialCache(root, searching),
  }));
  const cache = useMemo(
    () => (cacheState.root === root ? cacheState.map : initialCache(root, searching)),
    [cacheState, root, searching],
  );
  const setCache = useCallback(
    (update: (previous: ReadonlyMap<string, Level>) => ReadonlyMap<string, Level>) => {
      setCacheState((previous) => ({
        root,
        map: update(previous.root === root ? previous.map : initialCache(root, searching)),
      }));
    },
    [root, searching],
  );
  const [active, setActive] = useState<string | null>(null);
  const [menuFor, setMenuForState] = useState<string | null>(null);
  // The row whose actions menu is open, set with it: a closing menu reads it when it returns focus.
  const openMenu = useRef<string | null>(null);
  const setMenuFor = (id: string | null) => {
    openMenu.current = id;
    setMenuForState(id);
  };
  const [focusRequest, setFocusRequest] = useState<{ id: string; seq: number } | null>(null);
  const [moving, setMoving] = useState<{ row: TreeRow; start: MoveStart | null } | null>(null);
  const [deleting, setDeleting] = useState<TreeRow | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);

  const requestFocus = useCallback((id: string) => {
    setActive(id);
    setFocusRequest((previous) => ({ id, seq: (previous?.seq ?? 0) + 1 }));
  }, []);

  // Every known row by its leaf, and each row's children as shown.
  const { byId, childrenOf } = useMemo(() => {
    const rows = new Map<string, TreeRow>();
    if (rootRow !== null) rows.set(rootRow.leaf, rootRow);
    if (searching) {
      for (const row of root.children?.items ?? []) rows.set(row.leaf, row);
      const kids = (id: string): readonly TreeRow[] =>
        (root.children?.items ?? []).filter(
          (row) => row.parent === id && row.leaf !== rootRow?.leaf,
        );
      return { byId: rows, childrenOf: kids };
    }
    for (const level of cache.values()) for (const row of level.items) rows.set(row.leaf, row);
    return {
      byId: rows,
      childrenOf: (id: string): readonly TreeRow[] => cache.get(id)?.items ?? [],
    };
  }, [rootRow, root, searching, cache]);

  const nodes = useMemo(() => {
    const out: TreeNode[] = [];
    if (rootRow === null) return out;
    const visit = (
      row: TreeRow,
      level: number,
      posinset: number,
      setsize: number,
      parentId: string | null,
    ) => {
      const kids = childrenOf(row.leaf);
      let state: boolean | undefined;
      if (searching) state = kids.length > 0 ? true : undefined;
      else state = hasChildren(row) ? expanded.has(row.leaf) : undefined;
      out.push({
        id: row.leaf,
        level,
        posinset,
        setsize,
        parentId,
        expanded: state,
        // An expanded item whose children are not loaded yet is loading them.
        busy: !searching && state === true && !cache.has(row.leaf),
        labelledBy: `tree-title-${row.leaf}`,
        describedBy: `tree-type-${row.leaf} tree-status-${row.leaf}`,
      });
      if (state === true) {
        // The size of a level is its number of children, also before all of them are loaded.
        const total = searching
          ? kids.length
          : Math.max(cache.get(row.leaf)?.total ?? 0, kids.length);
        kids.forEach((kid, index) => {
          visit(kid, level + 1, index + 1, total, row.leaf);
        });
        if (total > kids.length) {
          out.push({
            id: `${MORE}${row.leaf}`,
            level: level + 1,
            posinset: kids.length + 1,
            setsize: total,
            parentId: row.leaf,
            expanded: undefined,
            busy: false,
            labelledBy: `tree-title-${MORE}${row.leaf}`,
          });
        }
      }
    };
    visit(rootRow, 1, 1, 1, null);
    return out;
  }, [rootRow, childrenOf, searching, expanded, cache]);

  // Expanded items whose children are not loaded yet read them, level by level. A request is made
  // once per item and `root`; a failed one collapses the item again.
  const requested = useRef<{ root: RootProp; ids: Set<string> }>({ root, ids: new Set() });
  useEffect(() => {
    if (searching || data === null) return;
    if (requested.current.root !== root) requested.current = { root, ids: new Set() };
    const pending = requested.current.ids;
    for (const node of nodes) {
      if (node.expanded !== true || cache.has(node.id) || pending.has(node.id)) continue;
      const id = node.id;
      pending.add(id);
      data
        .read("tree_list", { site, panel: handle, parent: id })
        .then((page) => {
          setCache((previous) =>
            new Map(previous).set(id, { items: page.items, total: page.total }),
          );
        })
        .catch(() => {
          pending.delete(id);
          toasts.error(t("error.actionFailed"));
          setExpanded((previous) => {
            const next = new Set(previous);
            next.delete(id);
            return next;
          });
        });
    }
  }, [nodes, cache, searching, data, root, site, handle, toasts, setCache]);

  const toggle = (id: string, expand: boolean) => {
    if (searching) return;
    setExpanded((previous) => {
      const next = new Set(previous);
      if (expand) next.add(id);
      else next.delete(id);
      writeExpanded(storageKey, next);
      return next;
    });
  };

  // "Show {n} more": the next page of a level, appended. Resolves to the rows it added.
  const loadMore = async (parent: string): Promise<readonly TreeRow[]> => {
    const level = cache.get(parent);
    if (data === null || level === undefined) return [];
    try {
      const page = await data.read("tree_list", {
        site,
        panel: handle,
        parent,
        page: nextPage(level),
      });
      const known = new Set(level.items.map((row) => row.leaf));
      setCache((previous) => {
        const current = previous.get(parent) ?? level;
        return new Map(previous).set(parent, appendPage(current, page));
      });
      return page.items.filter((row) => !known.has(row.leaf));
    } catch {
      toasts.error(t("error.actionFailed"));
      return [];
    }
  };
  const openNode = (id: string) => {
    if (id.startsWith(MORE)) {
      const parent = id.slice(MORE.length);
      void loadMore(parent).then((added) => {
        const [first] = added;
        if (first !== undefined) requestFocus(first.leaf);
      });
      return;
    }
    open(id);
  };

  // Search: 250 ms after the last keystroke; clearing it restores the stored expand state. The
  // field follows `q` when a navigation changes it (a sidebar link to this panel drops it).
  const [text, setText] = useState(q);
  const sent = useRef(q);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => {
    if (q !== sent.current) {
      sent.current = q;
      setText(q);
    }
  }, [q]);
  useEffect(
    () => () => {
      if (timer.current !== null) clearTimeout(timer.current);
    },
    [],
  );
  const onSearch = (value: string) => {
    setText(value);
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      timer.current = null;
      sent.current = value.trim();
      const next = { ...query };
      if (value.trim() === "") delete next["q"];
      else next["q"] = value.trim();
      void router.navigate(`/admin/sites/${site}/panels/${handle}${searchOf(next)}`, {
        replace: true,
      });
    }, PICKER_SEARCH_DEBOUNCE_MS);
  };

  const canEdit = mayInPanel(session, site, handle, "edit");
  const canMove = mayInPanel(session, site, handle, "move");
  const canDelete = mayInPanel(session, site, handle, "delete");
  const typeLabel = (type: string): string => {
    const description = schema === null ? null : contentTypeOf(schema, type);
    return description === null ? type : pickLabel(description.label, language);
  };
  const childTypes = (row: TreeRow): readonly string[] => {
    if (schema === null) return [];
    const type = contentTypeOf(schema, row.content_type);
    if (type === null) return [];
    return type.children.filter(
      (child) => contentTypeOf(schema, child)?.routable === type.routable,
    );
  };
  const createUrl = (type: string, parent: string) =>
    `/admin/sites/${site}/leaves/new?type=${type}&parent=${parent}`;
  const titleOf = (row: TreeRow) => (row.title === "" ? t("common.untitled") : row.title);
  const siblingsOf = (row: TreeRow): readonly TreeRow[] =>
    row.parent === null ? [row] : childrenOf(row.parent);

  const open = (id: string) => {
    void router.navigate(`/admin/sites/${site}/leaves/${id}`);
  };

  const reorder = async (row: TreeRow, position: Position) => {
    if (data === null) return;
    const result = await runAction({
      data,
      session: sessionStore,
      toasts,
      perform: () => data.dispatch("leaf_reorder", { leaf: row.leaf, position }),
      successText: () => t("tree.orderSaved"),
    });
    if (result !== undefined) requestFocus(row.leaf);
  };

  const menuItems = (row: TreeRow): MenuItem[] => {
    const items: MenuItem[] = [
      {
        label: t("tree.open"),
        onSelect: () => {
          open(row.leaf);
        },
      },
    ];
    const types = childTypes(row);
    if (canEdit && types.length > 0) {
      const [only] = types;
      items.push(
        types.length === 1 && only !== undefined
          ? {
              label: t("tree.addChild"),
              onSelect: () => {
                void router.navigate(createUrl(only, row.leaf));
              },
            }
          : {
              label: t("tree.addChild"),
              children: types.map((type) => ({
                label: typeLabel(type),
                onSelect: () => {
                  void router.navigate(createUrl(type, row.leaf));
                },
              })),
            },
      );
    }
    const isRoot = row.leaf === rootRow?.leaf;
    if (canMove && !isRoot) {
      const siblings = siblingsOf(row);
      const index = siblings.findIndex((sibling) => sibling.leaf === row.leaf);
      const previous = siblings[index - 1];
      const next = siblings[index + 1];
      const level = row.parent === null ? undefined : cache.get(row.parent);
      const moreFollow = level !== undefined && level.total > level.items.length;
      items.push(
        {
          label: t("tree.move"),
          onSelect: () => {
            setMoving({ row, start: null });
          },
        },
        // A search shows only the matches and their ancestors, so the siblings next to a row are
        // not known: reordering waits for the search to be cleared, as dragging does.
        {
          label: t("tree.moveUp"),
          disabled: searching || previous === undefined,
          onSelect: () => {
            if (!searching && previous !== undefined) void reorder(row, { before: previous.leaf });
          },
        },
        {
          label: t("tree.moveDown"),
          disabled: searching || (next === undefined && !moreFollow),
          onSelect: () => {
            if (searching) return;
            if (next !== undefined) void reorder(row, { after: next.leaf });
            else if (moreFollow && row.parent !== null) {
              // The next sibling is on the level's next page: load it, then move after it.
              void loadMore(row.parent).then((added) => {
                const [first] = added;
                if (first !== undefined) void reorder(row, { after: first.leaf });
              });
            }
          },
        },
      );
    }
    if (canDelete && !isRoot)
      items.push({
        label: t("leaf.delete"),
        onSelect: () => {
          setDeleting(row);
        },
      });
    return items;
  };

  // Dragging a row: before, after or inside the row under the pointer, where the move is valid.
  const isDescendantOf = (row: TreeRow, ancestor: string): boolean => {
    let current: TreeRow | undefined = row;
    const seen = new Set<string>();
    while (current !== undefined && current.parent !== null && !seen.has(current.leaf)) {
      seen.add(current.leaf);
      if (current.parent === ancestor) return true;
      current = byId.get(current.parent);
    }
    return false;
  };
  const allows = (parent: TreeRow | undefined, child: TreeRow): boolean =>
    parent !== undefined &&
    (parent.children_panel === null || parent.children_panel === undefined) &&
    childTypes(parent).includes(child.content_type);
  const validDrop = (dragged: TreeRow, target: TreeRow, position: DropPosition): boolean => {
    if (target.leaf === dragged.leaf || isDescendantOf(target, dragged.leaf)) return false;
    if (position === "inside") return allows(target, dragged);
    if (target.leaf === rootRow?.leaf || target.parent === null) return false;
    return allows(byId.get(target.parent), dragged);
  };
  const dragState = useRef<{ leaf: string; x: number; y: number; moved: boolean } | null>(null);
  const dragRef = useRef<Drag | null>(null);
  const updateDrag = (next: Drag | null) => {
    dragRef.current = next;
    setDrag(next);
  };
  // Set when a drag ends, so the click of the same gesture does not open the row's leaf.
  const suppressClick = useRef(false);
  const wrapper = useRef<HTMLDivElement>(null);
  // Removes the window listeners of the drag in progress; called when it ends and on unmount.
  const endDragListeners = useRef<(() => void) | null>(null);
  useEffect(
    () => () => {
      endDragListeners.current?.();
    },
    [],
  );

  const onRowPointerDown = (row: TreeRow, event: ReactPointerEvent<HTMLDivElement>) => {
    // A new gesture: a click it ends with is its own. When the previous drag ended away from a
    // title, no click took the flag it left.
    suppressClick.current = false;
    if (!canMove || searching || event.button !== 0 || row.leaf === rootRow?.leaf) return;
    if ((event.target as HTMLElement).closest("button, a") !== null) return;
    dragState.current = { leaf: row.leaf, x: event.clientX, y: event.clientY, moved: false };
    const onMove = (move: PointerEvent) => {
      const state = dragState.current;
      if (state === null) return;
      if (!state.moved && Math.hypot(move.clientX - state.x, move.clientY - state.y) < 5) return;
      state.moved = true;
      const element = document
        .elementFromPoint(move.clientX, move.clientY)
        ?.closest<HTMLElement>("[data-tree-id]");
      const targetId = element?.dataset["treeId"] ?? null;
      const dragged = byId.get(state.leaf);
      const target = targetId === null ? undefined : byId.get(targetId);
      if (
        element === null ||
        element === undefined ||
        dragged === undefined ||
        target === undefined
      ) {
        updateDrag({
          leaf: state.leaf,
          target: null,
          position: "inside",
          valid: false,
          indicator: null,
        });
        return;
      }
      const rect = element.getBoundingClientRect();
      const offset = move.clientY - rect.top;
      const position: DropPosition =
        offset < rect.height * 0.25 ? "before" : offset > rect.height * 0.75 ? "after" : "inside";
      const valid = validDrop(dragged, target, position);
      const outer = wrapper.current?.getBoundingClientRect();
      const top = rect.top - (outer?.top ?? 0);
      updateDrag({
        leaf: state.leaf,
        target: target.leaf,
        position,
        valid,
        indicator: !valid
          ? null
          : position === "inside"
            ? { top, height: rect.height }
            : { top: position === "before" ? top - 1 : top + rect.height - 1, height: 2 },
      });
    };
    const stop = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      endDragListeners.current = null;
    };
    const onUp = () => {
      stop();
      const state = dragState.current;
      const current = dragRef.current;
      dragState.current = null;
      updateDrag(null);
      if (state?.moved === true) {
        suppressClick.current = true;
        if (current !== null && current.valid && current.target !== null) drop(current);
      }
    };
    // The browser took the pointer (a scroll, a system gesture): the drag ends without a drop.
    const onCancel = () => {
      stop();
      dragState.current = null;
      updateDrag(null);
    };
    endDragListeners.current?.();
    endDragListeners.current = stop;
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onCancel);
  };

  const drop = (current: Drag) => {
    const dragged = byId.get(current.leaf);
    const target = current.target === null ? undefined : byId.get(current.target);
    if (dragged === undefined || target === undefined) return;
    const parent =
      current.position === "inside"
        ? target
        : target.parent === null
          ? undefined
          : byId.get(target.parent);
    if (parent === undefined) return;
    const position: Position =
      current.position === "inside"
        ? "last"
        : current.position === "before"
          ? { before: target.leaf }
          : { after: target.leaf };
    if (parent.leaf === dragged.parent) {
      if (current.position !== "inside") void reorder(dragged, position);
      return;
    }
    setMoving({ row: dragged, start: { parent, position } });
  };

  const indicator = drag?.indicator ?? null;

  const rootTypes = rootRow === null ? [] : childTypes(rootRow);
  const [firstType] = rootTypes;
  const addLabel = firstType === undefined ? "" : t("list.add", { type: typeLabel(firstType) });
  const addControl =
    rootRow === null || firstType === undefined || !canEdit ? null : rootTypes.length === 1 ? (
      <Button
        variant="primary"
        onClick={() => {
          void router.navigate(createUrl(firstType, rootRow.leaf));
        }}
      >
        <Icon icon={Plus} name="plus" />
        {addLabel}
      </Button>
    ) : (
      <Menu
        label={addLabel}
        triggerClassName="inline-flex h-8 items-center gap-2 rounded-md border border-transparent bg-accent px-3 text-base font-medium text-on-accent hover:bg-accent-hover"
        trigger={
          <>
            <Icon icon={Plus} name="plus" />
            {addLabel}
            <Icon icon={ChevronDown} name="chevron-down" />
          </>
        }
        items={rootTypes.map((type) => ({
          label: typeLabel(type),
          onSelect: () => {
            void router.navigate(createUrl(type, rootRow.leaf));
          },
        }))}
      />
    );
  const emptySubtree = !searching && rootRow !== null && (root.children?.total ?? 0) === 0;
  const firstPlural =
    firstType === undefined || schema === null
      ? ""
      : pickLabel(contentTypeOf(schema, firstType)?.label_plural ?? { en: "" }, language);
  // `total` of a search counts every match (actions.md 8.7); the page shows the first of them.
  const shownMatches = searching
    ? (root.children?.items ?? []).filter((row) => row.matched === true).length
    : 0;
  const matches = searching ? Math.max(root.children?.total ?? 0, shownMatches) : 0;

  const renderRow = (node: TreeNode) => {
    if (node.id.startsWith(MORE)) {
      const level = cache.get(node.id.slice(MORE.length));
      return (
        <div
          className="relative flex h-10 items-center border-b border-border-default pr-2 hover:bg-surface-sunken"
          style={{ paddingLeft: `${String((node.level - 1) * 20 + 12 + 28)}px` }}
        >
          <IndentGuides level={node.level} />
          <span
            id={`tree-title-${node.id}`}
            className="cursor-pointer text-accent"
            onClick={() => {
              openNode(node.id);
            }}
          >
            {t("tree.showMore", { n: level === undefined ? 0 : remaining(level) })}
          </span>
        </div>
      );
    }
    const row = byId.get(node.id);
    if (row === undefined) return null;
    const title = titleOf(row);
    const childPanel =
      row.children_panel === null || row.children_panel === undefined || schema === null
        ? null
        : panelOf(schema, group, row.children_panel);
    const openIn =
      childPanel === null ? "" : t("tree.openIn", { panel: pickLabel(childPanel.label, language) });
    return (
      <div
        className="relative flex h-10 items-center gap-2 border-b border-border-default pr-3 hover:bg-surface-sunken"
        style={{ paddingLeft: `${String((node.level - 1) * 20 + 12)}px` }}
        onPointerDown={(event) => {
          onRowPointerDown(row, event);
        }}
      >
        <IndentGuides level={node.level} />
        <span
          aria-hidden="true"
          className="inline-flex size-5 items-center justify-center text-muted"
          onClick={() => {
            if (node.expanded !== undefined) toggle(node.id, !node.expanded);
          }}
        >
          {node.expanded === undefined ? null : (
            <Icon icon={node.expanded ? ChevronDown : ChevronRight} name="chevron" />
          )}
        </span>
        <span aria-hidden="true" className="inline-flex text-text">
          <Icon
            icon={row.path === "/" ? House : FileText}
            name={row.path === "/" ? "house" : "file-text"}
          />
        </span>
        <span
          id={`tree-title-${row.leaf}`}
          className={
            row.status === "disabled" ? "cursor-pointer text-muted" : "cursor-pointer text-text"
          }
          onClick={() => {
            if (suppressClick.current) {
              suppressClick.current = false;
              return;
            }
            open(row.leaf);
          }}
        >
          {title}
        </span>
        <span className="flex-1" />
        {childPanel === null ? null : (
          <Link
            to={`/admin/sites/${site}/panels/${childPanel.handle}`}
            tabIndex={-1}
            className="text-sm"
          >
            {openIn}
          </Link>
        )}
        {/* The item is named by its title and described by its type and status (`describedBy`). */}
        <span id={`tree-type-${row.leaf}`} className="w-36 shrink-0 pl-4 text-sm text-muted">
          {typeLabel(row.content_type)}
        </span>
        <span className="w-44 shrink-0">
          <StatusBadge status={row.status} textId={`tree-status-${row.leaf}`} />
        </span>
        <Menu
          label={t("tree.actionsFor", { title })}
          open={menuFor === row.leaf}
          onOpenChange={(next) => {
            setMenuFor(next ? row.leaf : null);
          }}
          triggerTabIndex={-1}
          triggerClassName="inline-flex size-7 items-center justify-center rounded-md text-muted hover:bg-surface-sunken data-popup-open:bg-surface-sunken"
          // The popup leaves a frame after the menu closes. When another row's menu opened in
          // that frame, focus stays there: taking it back would close that menu (focus-out).
          finalFocus={() =>
            openMenu.current !== null && openMenu.current !== row.leaf
              ? false
              : (document.querySelector<HTMLElement>(`[data-tree-id="${row.leaf}"]`) ?? true)
          }
          trigger={<Icon icon={Ellipsis} name="ellipsis" />}
          items={menuItems(row)}
        />
      </div>
    );
  };

  return (
    <section className="flex flex-col gap-4">
      <ActionBar className="justify-between">
        <ScreenHeading title={panelName} />
        {emptySubtree ? null : addControl}
      </ActionBar>
      <ScreenToolbar>
        <SearchInput
          label={t("list.search", { panel: panelName })}
          value={text}
          onChange={(event) => {
            onSearch(event.target.value);
          }}
        />
        {searching ? (
          <span className="text-base text-muted">{t("tree.matches", { n: matches })}</span>
        ) : null}
      </ScreenToolbar>
      <div
        ref={wrapper}
        className={clsx(
          "relative border border-border-default bg-surface [&_[role=treeitem]:last-child>div]:border-b-0",
          drag !== null && "select-none",
        )}
      >
        {/* The column headers repeat what each item's description says, for the eye only. */}
        <div
          aria-hidden="true"
          className="flex h-10 items-center gap-2 border-b border-border-default bg-bg pr-3 pl-3 text-sm font-medium text-muted"
        >
          <span className="flex-1">{t("tree.col.title")}</span>
          <span className="w-36 shrink-0 pl-4">{t("tree.col.type")}</span>
          <span className="w-44 shrink-0">{t("tree.col.status")}</span>
          <span className="w-7 shrink-0" />
        </div>
        <Tree
          label={panelName}
          nodes={nodes}
          activeId={active}
          onActiveChange={setActive}
          onToggle={toggle}
          onOpen={openNode}
          onMenu={(id) => {
            if (!id.startsWith(MORE)) setMenuFor(id);
          }}
          renderRow={renderRow}
          focusRequest={focusRequest}
        />
        {indicator === null ? null : (
          <div
            data-testid="drop-indicator"
            className={
              indicator.height > 2
                ? "pointer-events-none absolute inset-x-0 rounded-md border-2 border-accent"
                : "pointer-events-none absolute inset-x-0 bg-accent"
            }
            style={{ top: `${String(indicator.top)}px`, height: `${String(indicator.height)}px` }}
          />
        )}
      </div>
      {searching && matches > shownMatches ? (
        <p className="text-base text-muted">{t("tree.searchCapped")}</p>
      ) : null}
      {emptySubtree ? (
        <div className="flex flex-col items-start gap-3">
          <p className="text-base text-text">{t("list.empty", { plural: firstPlural })}</p>
          {addControl}
        </div>
      ) : null}

      {moving === null ? null : (
        <MoveDialog
          open
          onClose={() => {
            setMoving(null);
          }}
          leaf={moving.row}
          site={site}
          panel={handle}
          candidates={[...byId.values()]}
          start={moving.start}
          onMoved={(leaf, parent) => {
            setExpanded((previous) => {
              const next = new Set(previous).add(parent);
              writeExpanded(storageKey, next);
              return next;
            });
            requestFocus(leaf);
          }}
        />
      )}
      {deleting === null ? null : (
        <DeleteLeafDialog
          open
          onClose={() => {
            setDeleting(null);
          }}
          leaf={deleting.leaf}
          title={titleOf(deleting)}
          groupName={place?.group.name ?? ""}
          onDeleted={(leaf) => {
            setExpanded((previous) => {
              const next = new Set(previous);
              next.delete(leaf);
              return next;
            });
          }}
        />
      )}
    </section>
  );
}
