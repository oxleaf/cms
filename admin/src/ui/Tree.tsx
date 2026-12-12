import { clsx } from "clsx";
import { useEffect, useRef, type KeyboardEvent, type ReactNode } from "react";

/** One visible item of a tree, in display order. */
export interface TreeNode {
  id: string;
  level: number;
  setsize: number;
  posinset: number;
  /** `true` or `false` for an item with children to show; `undefined` for one without. */
  expanded?: boolean;
  /** Its children are loading. */
  busy?: boolean;
  parentId: string | null;
  /** The id of the element that names the item. */
  labelledBy: string;
  /** The ids of the elements that describe the item, separated by spaces. */
  describedBy?: string;
  /** The item is the selected one of a tree that has a selection (`aria-selected`). */
  selected?: boolean;
}

/**
 * A tree (WAI-ARIA tree pattern) over the visible items: one item is in the tab order (roving
 * tabindex); the arrows move, expand and collapse, Home and End jump, Enter opens and Shift+F10 or
 * the context-menu key opens the item's actions.
 */
export function Tree({
  label,
  nodes,
  activeId,
  onActiveChange,
  onToggle,
  onOpen,
  onMenu,
  renderRow,
  focusRequest,
}: {
  label: string;
  nodes: readonly TreeNode[];
  activeId: string | null;
  onActiveChange: (id: string) => void;
  onToggle: (id: string, expand: boolean) => void;
  onOpen: (id: string) => void;
  onMenu: (id: string) => void;
  renderRow: (node: TreeNode) => ReactNode;
  /** Moves focus to an item once it is rendered; a new `seq` asks again. */
  focusRequest?: { id: string; seq: number } | null;
}) {
  const refs = useRef(new Map<string, HTMLLIElement>());
  const active = nodes.some((node) => node.id === activeId) ? activeId : (nodes[0]?.id ?? null);
  const handledRequest = useRef(0);

  useEffect(() => {
    if (focusRequest === null || focusRequest === undefined) return;
    if (focusRequest.seq <= handledRequest.current) return;
    const element = refs.current.get(focusRequest.id);
    if (element === undefined) return;
    handledRequest.current = focusRequest.seq;
    element.focus();
  });

  const focusNode = (id: string | undefined) => {
    if (id === undefined) return;
    onActiveChange(id);
    refs.current.get(id)?.focus();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLLIElement>, node: TreeNode, index: number) => {
    if (event.target !== event.currentTarget) return;
    switch (event.key) {
      case "ArrowDown":
        focusNode(nodes[index + 1]?.id);
        break;
      case "ArrowUp":
        focusNode(nodes[index - 1]?.id);
        break;
      case "ArrowRight":
        if (node.expanded === false) {
          onToggle(node.id, true);
        } else if (node.expanded === true) {
          const child = nodes[index + 1];
          if (child !== undefined && child.parentId === node.id) focusNode(child.id);
        }
        break;
      case "ArrowLeft":
        if (node.expanded === true) onToggle(node.id, false);
        else if (node.parentId !== null) focusNode(node.parentId);
        break;
      case "Home":
        focusNode(nodes[0]?.id);
        break;
      case "End":
        focusNode(nodes[nodes.length - 1]?.id);
        break;
      case "Enter":
        onOpen(node.id);
        break;
      case "ContextMenu":
        onMenu(node.id);
        break;
      case "F10":
        if (!event.shiftKey) return;
        onMenu(node.id);
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  return (
    <ul role="tree" aria-label={label} className="flex flex-col">
      {nodes.map((node, index) => (
        <li
          key={node.id}
          ref={(element) => {
            if (element === null) refs.current.delete(node.id);
            else refs.current.set(node.id, element);
          }}
          role="treeitem"
          aria-level={node.level}
          aria-setsize={node.setsize}
          aria-posinset={node.posinset}
          aria-expanded={node.expanded}
          aria-busy={node.busy === true ? true : undefined}
          aria-selected={node.selected}
          aria-labelledby={node.labelledBy}
          aria-describedby={node.describedBy}
          tabIndex={node.id === active ? 0 : -1}
          data-tree-id={node.id}
          onFocus={(event) => {
            if (event.target === event.currentTarget) onActiveChange(node.id);
          }}
          onKeyDown={(event) => {
            onKeyDown(event, node, index);
          }}
          className={clsx("rounded-md outline-offset-[-2px]")}
        >
          {renderRow(node)}
        </li>
      ))}
    </ul>
  );
}
