import { ChevronDown, ChevronRight, Ellipsis } from "lucide-react";
import { clsx } from "clsx";
import { useMemo, useState, type DragEvent } from "react";
import { t } from "../i18n";
import { Icon } from "../ui/Icon";
import { Menu, type MenuItem } from "../ui/Menu";
import { Tree, type TreeNode } from "../ui/Tree";

/** One folder as `folder_list` lists it. */
export interface FolderRow {
  path: string;
  name: string;
  parent: string;
  asset_count: number;
  folder_count: number;
}

/** The tree id of "All assets": no folder path starts with "/". */
const ROOT = "/";

/** The data type a dragged asset card carries: the identifiers of the assets, comma separated. */
export const ASSET_DRAG_TYPE = "application/x-oxleaf-assets";

/** The folders of `folder_list`, whatever the prop holds. */
export function foldersOf(value: unknown): FolderRow[] {
  const items = (value as { items?: unknown } | null | undefined)?.items;
  return Array.isArray(items) ? (items as FolderRow[]) : [];
}

/** The paths of `path` and every folder above it: `images/team` → `images`, `images/team`. */
export function ancestorsOf(path: string): string[] {
  const segments = path.split("/");
  return segments.map((_, index) => segments.slice(0, index + 1).join("/"));
}

/**
 * The tree "Folders": the root item "All assets" and every folder below it, a folder's subfolders
 * shown while it is expanded. The selected folder (`null`: "All assets") has `aria-selected`.
 * With `actions` each folder has its menu "Actions for {folder}"; with `onDropAssets` asset cards
 * can be dropped on a folder.
 */
export function FolderTree({
  folders,
  selected,
  onSelect,
  actions,
  onDropAssets,
}: {
  folders: readonly FolderRow[];
  selected: string | null;
  onSelect: (folder: string | null) => void;
  actions?: (folder: FolderRow) => readonly MenuItem[];
  onDropAssets?: (folder: string, assets: readonly string[]) => void;
}) {
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(
    () => new Set(selected === null ? [] : ancestorsOf(selected).slice(0, -1)),
  );
  const [active, setActive] = useState<string | null>(null);
  const [dropTarget, setDropTarget] = useState<string | null>(null);
  const [menuFor, setMenuFor] = useState<string | null>(null);
  // A folder selected from elsewhere (a subfolder card, a new folder) opens its ancestors.
  const [seen, setSeen] = useState(selected);
  if (seen !== selected) {
    setSeen(selected);
    if (selected !== null) {
      const missing = ancestorsOf(selected)
        .slice(0, -1)
        .filter((path) => !expanded.has(path));
      if (missing.length > 0) setExpanded(new Set([...expanded, ...missing]));
    }
  }

  const byParent = useMemo(() => {
    const map = new Map<string, FolderRow[]>();
    for (const folder of folders) {
      const list = map.get(folder.parent.toLowerCase()) ?? [];
      list.push(folder);
      map.set(folder.parent.toLowerCase(), list);
    }
    return map;
  }, [folders]);
  const byPath = useMemo(() => new Map(folders.map((folder) => [folder.path, folder])), [folders]);

  const nodes: TreeNode[] = [
    {
      id: ROOT,
      level: 1,
      setsize: 1,
      posinset: 1,
      expanded: true,
      parentId: null,
      labelledBy: `folder-${ROOT}`,
      selected: selected === null,
    },
  ];
  const walk = (parent: string, parentId: string, level: number) => {
    const children = byParent.get(parent.toLowerCase()) ?? [];
    children.forEach((folder, index) => {
      const hasChildren = (byParent.get(folder.path.toLowerCase()) ?? []).length > 0;
      const open = hasChildren && expanded.has(folder.path);
      nodes.push({
        id: folder.path,
        level,
        setsize: children.length,
        posinset: index + 1,
        ...(hasChildren ? { expanded: open } : {}),
        parentId,
        labelledBy: `folder-${folder.path}`,
        selected: selected !== null && selected.toLowerCase() === folder.path.toLowerCase(),
      });
      if (open) walk(folder.path, folder.path, level + 1);
    });
  };
  walk("", ROOT, 2);

  const toggle = (id: string, expand: boolean) => {
    if (id === ROOT) return;
    setExpanded((previous) => {
      const next = new Set(previous);
      if (expand) next.add(id);
      else next.delete(id);
      return next;
    });
  };
  const open = (id: string) => {
    onSelect(id === ROOT ? null : id);
  };

  const dropProps = (id: string) =>
    onDropAssets === undefined || id === ROOT
      ? {}
      : {
          onDragOver: (event: DragEvent) => {
            if (!event.dataTransfer.types.includes(ASSET_DRAG_TYPE)) return;
            event.preventDefault();
            event.dataTransfer.dropEffect = "move";
            setDropTarget(id);
          },
          onDragLeave: () => {
            setDropTarget((current) => (current === id ? null : current));
          },
          onDrop: (event: DragEvent) => {
            const carried = event.dataTransfer.getData(ASSET_DRAG_TYPE);
            setDropTarget(null);
            if (carried === "") return;
            event.preventDefault();
            onDropAssets(id, carried.split(","));
          },
        };

  const renderRow = (node: TreeNode) => {
    const folder = node.id === ROOT ? null : (byPath.get(node.id) ?? null);
    const label = folder === null ? t("assets.allAssets") : folder.name;
    return (
      <div
        className={clsx(
          "flex h-8 items-center gap-1 rounded-md pr-1 hover:bg-surface-sunken",
          node.selected === true ? "bg-accent-subtle font-medium" : "",
          dropTarget === node.id ? "ring-2 ring-accent" : "",
        )}
        style={{ paddingLeft: `${String((node.level - 1) * 16 + 4)}px` }}
        {...dropProps(node.id)}
      >
        <span
          aria-hidden="true"
          className="inline-flex size-5 items-center justify-center text-muted"
          onClick={() => {
            if (node.expanded !== undefined) toggle(node.id, !node.expanded);
          }}
        >
          {node.expanded === undefined || node.id === ROOT ? null : (
            <Icon icon={node.expanded ? ChevronDown : ChevronRight} name="chevron" />
          )}
        </span>
        <span
          id={`folder-${node.id}`}
          className="flex-1 cursor-pointer truncate text-base text-text"
          onClick={() => {
            open(node.id);
          }}
        >
          {label}
        </span>
        {folder === null || actions === undefined ? null : (
          <Menu
            label={t("assets.folderActions", { folder: folder.name })}
            trigger={<Icon icon={Ellipsis} name="ellipsis" />}
            triggerTabIndex={-1}
            open={menuFor === folder.path}
            onOpenChange={(next) => {
              setMenuFor(next ? folder.path : null);
            }}
            items={actions(folder)}
          />
        )}
      </div>
    );
  };

  return (
    <Tree
      label={t("assets.folders")}
      nodes={nodes}
      activeId={active ?? (selected === null ? ROOT : selected)}
      onActiveChange={setActive}
      onToggle={toggle}
      onOpen={open}
      onMenu={(id) => {
        if (id !== ROOT && actions !== undefined) setMenuFor(id);
      }}
      renderRow={renderRow}
    />
  );
}
