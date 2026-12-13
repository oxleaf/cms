// The rich text "Link" popover: the link editor of the link field, without "Link text", with
// "Apply" and "Remove link".

import { useState } from "react";
import { t } from "../i18n";
import { AnchoredPopover } from "../ui/Popover";
import { Button } from "../ui/Button";
import { linkTargetProblem } from "../form/validation/richtext";
import { LinkEditor, type LinkValue } from "../form/references/LinkEditor";
import type { LinkAnswer } from "./linkEditor";

export function LinkPopover({
  id,
  open,
  anchor,
  current,
  linkTypes,
  schemes,
  onAnswer,
}: {
  id: string;
  open: boolean;
  anchor: Element | null;
  /** The link of the selection, or `null`. */
  current: Record<string, unknown> | null;
  linkTypes: readonly string[];
  schemes: readonly string[];
  onAnswer: (answer: LinkAnswer) => void;
}) {
  return (
    <AnchoredPopover
      open={open}
      onOpenChange={(next) => {
        if (!next) onAnswer({ action: "cancel" });
      }}
      anchor={anchor}
      title={t("richtext.link")}
      hideTitle
    >
      {open ? (
        <Body
          id={id}
          current={current}
          linkTypes={linkTypes}
          schemes={schemes}
          onAnswer={onAnswer}
        />
      ) : null}
    </AnchoredPopover>
  );
}

function Body({
  id,
  current,
  linkTypes,
  schemes,
  onAnswer,
}: {
  id: string;
  current: Record<string, unknown> | null;
  linkTypes: readonly string[];
  schemes: readonly string[];
  onAnswer: (answer: LinkAnswer) => void;
}) {
  const [draft, setDraft] = useState<LinkValue | null>(
    current === null ? null : (current as LinkValue),
  );
  const [attempted, setAttempted] = useState(false);

  const apply = () => {
    setAttempted(true);
    if (draft === null) return;
    if (linkTargetProblem(draft, schemes) !== null) return;
    onAnswer({ action: "apply", link: draft });
  };

  return (
    <div className="flex flex-col gap-3">
      <LinkEditor
        id={id}
        types={linkTypes}
        value={current}
        onChange={setDraft}
        withText={false}
        ownProblems
        revealProblems={attempted}
      />
      <div className="flex flex-wrap justify-end gap-2">
        {current === null ? null : (
          <Button
            onClick={() => {
              onAnswer({ action: "remove" });
            }}
          >
            {t("link.remove")}
          </Button>
        )}
        <Button variant="primary" onClick={apply}>
          {t("link.apply")}
        </Button>
      </div>
    </div>
  );
}
