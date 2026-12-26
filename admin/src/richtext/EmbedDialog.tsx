// The rich text "Video" dialog: the video editor of the embed field, with "Insert video" for a new
// video and "Apply" for the selected one.

import { useState } from "react";
import { embedOf, type Embed } from "../form/embed";
import { EmbedEditor } from "../form/references/EmbedEditor";
import { t } from "../i18n";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { DialogActions } from "../ui/DialogActions";

interface EmbedDialogProps {
  id: string;
  open: boolean;
  /** The selected video, or `null` to insert one. */
  current: Embed | null;
  /** The video to insert or to put in the selected one's place; `null` when the user cancels. */
  onAnswer: (embed: Embed | null) => void;
  /** The editable area, which gets the focus back. */
  finalFocus: () => HTMLElement;
}

export function EmbedDialog(props: EmbedDialogProps) {
  return (
    <Dialog
      open={props.open}
      onOpenChange={(next) => {
        if (!next) props.onAnswer(null);
      }}
      title={t("richtext.embed")}
      initialFocus={() => document.getElementById(props.id)}
      finalFocus={props.finalFocus}
    >
      {props.open ? <Body {...props} /> : null}
    </Dialog>
  );
}

function Body({ id, current, onAnswer }: EmbedDialogProps) {
  const [draft, setDraft] = useState<unknown>(current);
  const [attempted, setAttempted] = useState(false);
  const [loading, setLoading] = useState(false);
  const embed = embedOf(draft);
  const problem = attempted && embed === null ? t("validation.embedProvider") : null;
  return (
    <div className="flex flex-col gap-4">
      <EmbedEditor
        id={id}
        value={draft}
        update={setDraft}
        describedBy={problem === null ? undefined : `${id}-problem`}
        invalid={problem !== null}
        onLoading={setLoading}
      />
      {problem === null ? null : (
        <p id={`${id}-problem`} className="text-sm text-danger">
          {problem}
        </p>
      )}
      <DialogActions>
        <Button
          onClick={() => {
            onAnswer(null);
          }}
        >
          {t("common.cancel")}
        </Button>
        {/* While its details are on their way the video would go in without them. */}
        <Button
          variant="primary"
          busy={loading}
          onClick={() => {
            setAttempted(true);
            if (embed !== null) onAnswer(embed);
          }}
        >
          {current === null ? t("embed.insert") : t("link.apply")}
        </Button>
      </DialogActions>
    </div>
  );
}
