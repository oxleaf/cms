import { ActionBar } from "../../app/ActionBar";
// The three views of a resource: its index (a table), its create form on a page of its own, and
// the detail of one record. Each gets the screen's props `{ resource, data }` and finds the
// description by its handle.

import { useState } from "react";
import { useAdminRouter } from "../../app/adminRouter";
import { ScreenHeading } from "../../app/ScreenHeading";
import { EMPTY_DESCRIPTION } from "../../data/resources";
import { useSchema } from "../../data/schema";
import { useSession } from "../../data/session";
import { currentLanguage, setLanguage, t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Tabs } from "../../ui/Tabs";
import { useToasts } from "../../ui/Toast";
import { ToneBadge } from "../../ui/ToneBadge";
import { resourceOf, useDescription } from "../context";
import { showActionError } from "../errors";
import { memberAt, str, type RefScope } from "../refs";
import { textOf } from "../texts";
import type { ResourceJson, Rows } from "../types";
import { UnsupportedNode } from "../nodes/Cell";
import { adminPath, ControlHost } from "../nodes/Controls";
import { ResourceForm } from "../nodes/ResourceForm";
import { ResourceTable, indexUrl } from "../nodes/ResourceTable";
import { DetailSection } from "../nodes/Sections";

const HEADING_ID = "resource-heading";

function heading(): HTMLElement | null {
  return document.getElementById(HEADING_ID);
}

/**
 * The load error of a resource screen whose descriptions were never read (`resource_describe`
 * failed at boot, so `main.tsx` kept `EMPTY_DESCRIPTION`). "Try again" applies the active language
 * again: its hook in `App` reads `resource_describe` again and reloads the resource screen
 * (admin-architecture.md 9.5). While that read fails, the load error stays.
 */
function DescriptionLoadError() {
  const [busy, setBusy] = useState(false);
  return (
    <div role="alert" className="flex max-w-xl flex-col items-start gap-3">
      <p className="text-base text-text">{t("error.load")}</p>
      <Button
        busy={busy}
        onClick={() => {
          setBusy(true);
          void setLanguage(currentLanguage()).finally(() => {
            setBusy(false);
          });
        }}
      >
        {t("common.tryAgain")}
      </Button>
    </div>
  );
}

/** What the description lacks: unsupported, or the load error when it was never read. */
function Undescribed() {
  return useDescription() === EMPTY_DESCRIPTION ? <DescriptionLoadError /> : <UnsupportedNode />;
}

/** The description and the scope of the current screen. */
function useScreenResource(props: Record<string, unknown>): {
  resource: ResourceJson | null;
  scope: RefScope;
  query: Record<string, string>;
} {
  const description = useDescription();
  const session = useSession();
  const screen = useAdminRouter().useScreen();
  const handle = typeof props["resource"] === "string" ? props["resource"] : "";
  const resource = resourceOf(description, handle);
  return {
    resource,
    scope: {
      data: props["data"] ?? {},
      params: screen.params,
      user: session?.user.id ?? null,
      site: screen.params["site"] ?? null,
    },
    query: screen.query,
  };
}

/** The view `resource.index`. */
export function IndexView({ props }: { props: Record<string, unknown> }) {
  const router = useAdminRouter();
  const schema = useSchema();
  const { resource, scope, query } = useScreenResource(props);
  if (resource === null) return <Undescribed />;
  const textScope = { ...scope, resource, schema };
  return (
    <section className="flex flex-col gap-4">
      <ActionBar className="justify-between">
        <ScreenHeading id={HEADING_ID} title={textOf(resource.label, textScope)} />
        {resource.index.header_controls.length === 0 ? null : (
          <div className="flex gap-2">
            {resource.index.header_controls.map((control, index) => (
              <ControlHost
                key={index}
                control={control}
                resource={resource}
                scope={scope}
                mode="button"
              />
            ))}
          </div>
        )}
      </ActionBar>
      <ResourceTable
        headerControls={false}
        table={resource.index}
        resource={resource}
        rows={memberAt(scope.data, "rows") as Rows | null}
        scope={scope}
        query={query}
        options={memberAt(scope.data, "options")}
        heading={heading}
        idBase={resource.handle}
        onQuery={(next) => {
          void router.navigate(indexUrl(resource, scope.site, next), { replace: true });
        }}
      />
    </section>
  );
}

/** The view `resource.form`: a create form on a page of its own. */
export function FormView({ props }: { props: Record<string, unknown> }) {
  const router = useAdminRouter();
  const schema = useSchema();
  const toasts = useToasts();
  const { resource, scope } = useScreenResource(props);
  const form = resource?.create ?? null;
  if (resource === null || form === null) return <Undescribed />;
  const textScope = { ...scope, resource, schema };
  const title =
    form.title === null
      ? t("list.add", { type: textOf(resource.singular, textScope) })
      : textOf(form.title, textScope);
  return (
    <section className="flex max-w-2xl flex-col gap-4">
      <ActionBar>
        <ScreenHeading id={HEADING_ID} title={title} />
      </ActionBar>
      <ResourceForm
        form={form}
        resource={resource}
        scope={scope}
        input={{}}
        idPrefix="create-"
        guardTitle={title}
        onDone={async (output, sent) => {
          if (form.success.toast !== null) {
            toasts.success(textOf(form.success.toast, { ...textScope, input: sent, output }));
          }
          const key = memberAt(output, resource.record_key);
          if (form.success.then === "to_detail" && resource.paths.detail !== null && key !== null) {
            await router.navigate(adminPath(resource.paths.detail, scope.site, str(key)));
          } else {
            await router.navigate(adminPath(resource.paths.index, scope.site));
          }
        }}
        onError={(error) => {
          showActionError(error, form.errors, toasts, textScope);
        }}
      />
    </section>
  );
}

/** The view `resource.detail`. */
export function DetailView({ props }: { props: Record<string, unknown> }) {
  const router = useAdminRouter();
  const schema = useSchema();
  const { resource, scope: base, query } = useScreenResource(props);
  const detail = resource?.detail ?? null;
  if (resource === null || detail === null) return <Undescribed />;
  const record = memberAt(base.data, "record");
  const scope: RefScope = { ...base, record };
  const textScope = { ...scope, resource, schema };
  const recordId = str(memberAt(record, resource.record_key));
  const title = resource.title === null ? "" : str(memberAt(record, resource.title));
  const detailRead = { read: detail.read, keyInput: detail.key_input };
  const tab =
    detail.tabs.find((entry) => entry.handle === query["tab"])?.handle ??
    detail.tabs[0]?.handle ??
    null;
  const sections = (list: typeof detail.sections) =>
    list.map((section, index) => (
      <DetailSection
        key={index}
        section={section}
        resource={resource}
        scope={scope}
        recordId={recordId}
        detailRead={detailRead}
        heading={heading}
      />
    ));
  const badges = detail.badges.flatMap((badge, index) => {
    const tone = badge.tones[str(memberAt(record, badge.member))];
    return tone === undefined
      ? []
      : [
          <ToneBadge key={index} tone={tone.tone}>
            {textOf(tone.text, textScope)}
          </ToneBadge>,
        ];
  });
  return (
    <section className="flex flex-col gap-4">
      <ActionBar className="justify-between">
        <div className="flex items-center gap-2">
          <ScreenHeading id={HEADING_ID} title={title} />
          {badges}
        </div>
        {detail.header_controls.length === 0 ? null : (
          <div className="flex gap-2">
            {detail.header_controls.map((control, index) => (
              <ControlHost
                key={index}
                control={control}
                resource={resource}
                scope={scope}
                mode="button"
                record={record}
                source={{ ...detailRead, id: recordId }}
              />
            ))}
          </div>
        )}
      </ActionBar>
      {sections(detail.sections)}
      {detail.tabs.length === 0 || tab === null ? null : (
        <Tabs
          label={textOf(resource.singular, textScope)}
          value={tab}
          // A tab switch asks no guard (UX 3.2), so a form with unsaved changes must survive it.
          keepVisited
          onValueChange={(next) => {
            const search = new URLSearchParams({ ...query, tab: next }).toString();
            void router
              .navigate(
                `${adminPath(resource.paths.detail ?? resource.paths.index, scope.site, recordId)}?${search}`,
                {
                  replace: true,
                },
              )
              .then(() => router.reload(["related"]));
          }}
          tabs={detail.tabs.map((entry) => ({
            value: entry.handle,
            label: textOf(entry.label, textScope),
            panel: <div className="flex flex-col gap-4">{sections(entry.sections)}</div>,
          }))}
        />
      )}
    </section>
  );
}
