// What the tests of the resource renderer share: the session contexts of the UX fixture's users, the
// providers around a view, and builders of description nodes with every member present.

import type { ReactNode } from "react";
import type { AdminRouter } from "../../src/app/adminRouter";
import type { AdminData } from "../../src/data/client";
import { DescriptionContext, EMPTY_DESCRIPTION, TimeZoneContext } from "../../src/data/resources";
import { createSessionStore, type SessionData } from "../../src/data/session";
import type {
  ColumnJson,
  ControlJson,
  FormFieldJson,
  FormJson,
  ResourceDescription,
  ResourceJson,
  SuccessJson,
  TableJson,
  TextJson,
} from "../../src/resource/types";
import { uxSchema } from "../ux";
import { FormProviders } from "./providers";

type LeafAction = "view" | "edit" | "translate" | "publish" | "delete" | "move";

const ALL_ACTIONS: LeafAction[] = ["view", "edit", "publish", "delete", "move"];
const CORE_CAPABILITIES = [
  "assets.view",
  "assets.upload",
  "assets.edit",
  "assets.delete",
  "users.manage",
  "audit.view",
  "tokens.manage_all",
  "trash.empty",
];

function panelsOf(group: string): string[] {
  const entry = uxSchema.schema.panels?.find((candidate) => candidate.site_group === group);
  return entry?.sections.flatMap((section) => section.panels.map((panel) => panel.handle)) ?? [];
}

function site(
  handle: string,
  group: string,
  actions: LeafAction[],
  capabilities: string[],
  panels: string[] = panelsOf(group),
) {
  return {
    site: handle,
    site_group: group,
    leaf_actions: actions,
    capabilities,
    panels: panels.map((panel) => ({ panel, leaf_actions: actions })),
  };
}

const USERS = {
  ada: { name: "Ada Admin", roles: ["administrator"] },
  paula: { name: "Paula Publisher", roles: ["publisher"] },
  eddie: { name: "Eddie Editor", roles: ["editor"] },
  nora: { name: "Nora News", roles: ["editor"] },
} as const;

/** The session context of a user of the UX fixture, as `session_get` gives it. */
export function sessionOf(user: keyof typeof USERS, id = `u-${user}`): SessionData {
  const demo = (actions: LeafAction[], capabilities: string[], panels?: string[]) => [
    site("demo-en", "demo", actions, capabilities, panels),
    site("demo-nl", "demo", actions, capabilities, panels),
  ];
  const access =
    user === "ada"
      ? {
          capabilities: CORE_CAPABILITIES,
          sites: [
            ...demo(ALL_ACTIONS, ["redirects.view", "redirects.manage"]),
            site("brand-b-en", "brand-b", ALL_ACTIONS, ["redirects.view", "redirects.manage"]),
          ],
        }
      : user === "paula"
        ? {
            capabilities: ["assets.view", "assets.upload", "assets.edit", "assets.delete"],
            sites: demo(ALL_ACTIONS, ["redirects.view", "redirects.manage"]),
          }
        : {
            capabilities: ["assets.view", "assets.upload", "assets.edit"],
            sites: demo(
              ["view", "edit"],
              ["redirects.view"],
              user === "nora" ? ["news"] : undefined,
            ),
          };
  return {
    user: {
      id,
      name: USERS[user].name,
      email: `${user}@oxleaf.test`,
      admin_language: "en",
      theme: "system",
      roles: [...USERS[user].roles],
    },
    ui_state: { last_site: "demo-en", sidebar_collapsed: false, recent_leaves: [] },
    access,
  } as unknown as SessionData;
}

/** The providers around a resource view: data, schema, router, toasts, session, descriptions. */
export function ResourceProviders({
  data,
  router,
  session,
  description = EMPTY_DESCRIPTION,
  children,
}: {
  data?: AdminData;
  router?: AdminRouter;
  session?: SessionData;
  description?: ResourceDescription;
  children: ReactNode;
}) {
  return (
    <FormProviders
      {...(data === undefined ? {} : { data })}
      {...(router === undefined ? {} : { router })}
      session={createSessionStore(session ?? sessionOf("ada"))}
    >
      <DescriptionContext.Provider value={description}>
        <TimeZoneContext.Provider value="Europe/Amsterdam">{children}</TimeZoneContext.Provider>
      </DescriptionContext.Provider>
    </FormProviders>
  );
}

/** What follows a successful action. The member `then` is the description's own JSON name. */
export function success(then: SuccessJson["then"], toast: TextJson | null = null): SuccessJson {
  // The description's JSON names this member `then`; the object is never awaited.
  // oxlint-disable-next-line unicorn/no-thenable
  return { toast, then };
}

/** An extension text. */
export function text(value: string): TextJson {
  return { text: value };
}

/** A column with every member present. */
export function column(
  kind: string,
  member: string | null,
  header: string,
  extra: Partial<ColumnJson> = {},
): ColumnJson {
  return {
    kind,
    member,
    template: null,
    header: text(header),
    sort: null,
    link: null,
    null_text: null,
    fallback: null,
    secondary: null,
    tones: {},
    badges: [],
    source: null,
    site_member: null,
    widget: null,
    avatar: false,
    dots: {},
    ...extra,
  };
}

/** A control with every member present. */
export function control(
  kind: string,
  label: string,
  extra: Partial<ControlJson> = {},
): ControlJson {
  return {
    kind,
    action: null,
    by: null,
    label: text(label),
    needs: [],
    user_only: false,
    input: {},
    form: null,
    confirm: null,
    result: null,
    success: success("reload"),
    errors: {},
    visible_when: null,
    disabled_when: null,
    to: null,
    widget: null,
    ...extra,
  };
}

/** A form field with every member present. */
export function field(
  type: string,
  input: string,
  label: string,
  extra: Partial<FormFieldJson> = {},
): FormFieldJson {
  return {
    type,
    widget: null,
    input,
    label: text(label),
    required: false,
    help: null,
    default: null,
    prefill: input,
    options: null,
    limits: null,
    relation: null,
    link_types: null,
    url_accepts_path: false,
    items: [],
    ...extra,
  };
}

/** A form with every member present. */
export function form(
  action: string,
  fields: FormFieldJson[],
  extra: Partial<FormJson> = {},
): FormJson {
  return {
    kind: "form",
    mode: "create",
    layout: "dialog",
    title: text("Add item"),
    action,
    version: null,
    fields,
    submit: text("Create"),
    success: success("reload"),
    errors: {},
    ...extra,
  };
}

/** A table with every member present. */
export function table(read: string, extra: Partial<TableJson> = {}): TableJson {
  return {
    read,
    input: {},
    search: null,
    columns: [],
    filters: [],
    sort: null,
    row_controls: [],
    header_controls: [],
    intro: null,
    empty: null,
    filtered_empty: null,
    caption: text("Items"),
    ...extra,
  };
}

/** A resource `kit.items` with every member present. */
export function resource(extra: Partial<ResourceJson> = {}): ResourceJson {
  return {
    handle: "kit.items",
    namespace: "kit",
    scope: "install",
    label: text("Items"),
    singular: text("Item"),
    paths: { index: "/kit/items", create: null, detail: "/kit/items/{id}" },
    screens: { index: "resource.index", create: null, detail: "resource.detail" },
    needs: [],
    nav: true,
    record_key: "id",
    title: null,
    audit_target: null,
    fault: "resource.load",
    index: table("kit_item_list"),
    create: null,
    detail: null,
    ...extra,
  };
}

/** A description of these resources, with the extensions and labels given. */
export function describe(
  resources: ResourceJson[],
  extra: Partial<ResourceDescription> = {},
): ResourceDescription {
  return { ...EMPTY_DESCRIPTION, resources, ...extra };
}
