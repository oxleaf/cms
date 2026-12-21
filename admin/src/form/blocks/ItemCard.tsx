import { ChevronDown, ChevronRight, GripVertical, MoreHorizontal } from "lucide-react";
import type { CSSProperties, ReactNode, Ref } from "react";
import { t } from "../../i18n";
import { Icon } from "../../ui/Icon";
import { Menu, type MenuItem } from "../../ui/Menu";
import { useSelector } from "@tanstack/react-form";
import { itemMark } from "../follow";
import { isVisible, useFormState } from "../model";
import { formatFieldPath, parseFieldPath, startsWith } from "../paths";
import type { FieldPath } from "../types";
import { useFormContext } from "../Field";

/** What a sortable list hands an item's drag handle. */
export interface DragHandle {
  ref: Ref<HTMLButtonElement>;
  props: Record<string, unknown>;
}

/** Whether a visible problem lies inside `path`. */
export function useHasProblems(path: FieldPath): boolean {
  const { form } = useFormContext();
  return useFormState(form, (state) =>
    state.problems.some((problem) => startsWith(problem.path, path) && isVisible(state, problem)),
  );
}

/**
 * The follow marker of an item's header: "Not translated" or "Differs from {site}" when a field
 * below it shows that marker, also while the item is collapsed.
 */
function useItemFollowText(path: FieldPath): string | null {
  const { form, follow } = useFormContext();
  const pathKey = formatFieldPath(path);
  const mark = useSelector(form.api.store, (state) =>
    itemMark(follow?.state ?? null, parseFieldPath(pathKey), state.values, form.base),
  );
  useFormState(form, (state) => state.baseVersion);
  if (mark === "untranslated") return t("field.untranslated");
  if (mark === "differs" && follow !== null && follow !== undefined) {
    return t("field.differs", { site: follow.siteName });
  }
  return null;
}

/**
 * A block or list item: a `group` named "{label}: {summary}" with its header (drag handle, label,
 * summary, "Has problems", collapse button, actions menu) and, while expanded, its body.
 */
export function ItemCard({
  label,
  summary,
  path,
  compact = false,
  collapsed,
  onToggle,
  actions,
  handle,
  nodeRef,
  style,
  handleId,
  actionsId,
  menuFinalFocus,
  before,
  children,
}: {
  label: string;
  summary: string;
  path: FieldPath;
  /** A fieldless block has a label and actions only, even after Expand all. */
  compact?: boolean;
  collapsed: boolean;
  onToggle: () => void;
  actions: readonly MenuItem[];
  handle?: DragHandle | null;
  nodeRef?: Ref<HTMLDivElement>;
  style?: CSSProperties;
  /** The DOM id of the drag handle. */
  handleId?: string;
  /** The DOM id of the actions button. */
  actionsId?: string;
  /** Where focus goes when the actions menu closes; the actions button by default. */
  menuFinalFocus?: () => HTMLElement | boolean | null;
  /** Rendered first inside the card, such as a drop indicator. */
  before?: ReactNode;
  children: ReactNode;
}) {
  const hasProblems = useHasProblems(path);
  const followText = useItemFollowText(path);
  return (
    <div
      ref={nodeRef}
      style={style}
      role="group"
      aria-label={compact ? label : t("field.item", { label, summary })}
      className="relative flex flex-col rounded-md border border-border-default bg-surface"
    >
      {before}
      <div className="flex items-center gap-2 px-2 py-1.5">
        {handle === undefined || handle === null ? null : (
          <button
            ref={handle.ref}
            id={handleId}
            type="button"
            {...handle.props}
            aria-label={t("field.reorder", { label })}
            className="inline-flex size-7 cursor-grab items-center justify-center rounded-sm text-muted hover:bg-surface-sunken"
          >
            <Icon icon={GripVertical} name="grip-vertical" />
          </button>
        )}
        <span className="text-base font-medium text-text">{label}</span>
        <span className="min-w-0 flex-1 truncate text-base text-muted">
          {compact ? null : summary}
        </span>
        {followText === null ? null : (
          <span className="inline-flex items-center rounded-sm bg-surface-sunken px-1.5 text-xs font-medium text-muted">
            {followText}
          </span>
        )}
        {hasProblems ? <span className="text-sm text-danger">{t("field.hasProblems")}</span> : null}
        {compact ? null : (
          <button
            type="button"
            aria-expanded={!collapsed}
            aria-label={collapsed ? t("field.expand", { label }) : t("field.collapse", { label })}
            onClick={onToggle}
            className="inline-flex size-7 items-center justify-center rounded-sm text-muted hover:bg-surface-sunken"
          >
            <Icon
              icon={collapsed ? ChevronRight : ChevronDown}
              name={collapsed ? "chevron-right" : "chevron-down"}
            />
          </button>
        )}
        {actions.length === 0 ? null : (
          <Menu
            label={t("field.actionsFor", { label })}
            trigger={<Icon icon={MoreHorizontal} name="more-horizontal" />}
            items={actions}
            {...(actionsId === undefined ? {} : { triggerId: actionsId })}
            {...(menuFinalFocus === undefined
              ? {}
              : { finalFocus: () => menuFinalFocus() ?? true })}
          />
        )}
      </div>
      {compact || collapsed ? null : (
        <div className="flex flex-col gap-4 border-t border-border-default p-3">{children}</div>
      )}
    </div>
  );
}
