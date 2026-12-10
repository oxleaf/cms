import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeAll, expect, test } from "vitest";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { AlertDialog } from "./AlertDialog";
import { Checkbox } from "./Checkbox";
import { Combobox } from "./Combobox";
import { Dialog } from "./Dialog";
import { Menu } from "./Menu";
import { Popover } from "./Popover";
import { ProgressBar } from "./ProgressBar";
import { RadioGroup } from "./RadioGroup";
import { Select } from "./Select";
import { Switch } from "./Switch";
import { Tabs } from "./Tabs";
import { ToastProvider, ToastRegion, useToasts } from "./Toast";
import { Tooltip } from "./Tooltip";

beforeAll(() => {
  setMessages("en", english);
});

// One render per primitive the design system wraps from Base UI: each renders with its role and
// accessible name.

test("the dialog renders as a modal dialog with its title", () => {
  render(
    <Dialog open onOpenChange={() => {}} title="Probe dialog">
      <p>content</p>
    </Dialog>,
  );
  expect(screen.getByRole("dialog", { name: "Probe dialog" })).toBeDefined();
});

test("the alert dialog renders as an alert dialog with its title", () => {
  render(
    <AlertDialog open onOpenChange={() => {}} title="Probe alert">
      <span />
    </AlertDialog>,
  );
  expect(screen.getByRole("alertdialog", { name: "Probe alert" })).toBeDefined();
});

test("the menu, the popover and the select open their popups", async () => {
  render(
    <>
      <Menu
        label="Probe menu"
        trigger={<span>open</span>}
        items={[{ label: "First", onSelect: () => {} }]}
      />
      <Popover trigger={<button type="button">Probe popover</button>} title="Probe title">
        <p>popover body</p>
      </Popover>
      <Select
        label="Probe select"
        value="a"
        options={[
          { value: "a", label: "Option A" },
          { value: "b", label: "Option B" },
        ]}
        onValueChange={() => {}}
      />
    </>,
  );
  await userEvent.click(screen.getByRole("button", { name: "Probe menu" }));
  expect(await screen.findByRole("menuitem", { name: "First" })).toBeDefined();
  await userEvent.keyboard("{Escape}");
  await userEvent.click(screen.getByRole("button", { name: "Probe popover" }));
  expect(await screen.findByText("popover body")).toBeDefined();
  await userEvent.keyboard("{Escape}");
  await userEvent.click(screen.getByRole("combobox", { name: "Probe select" }));
  expect(await screen.findByRole("option", { name: "Option B" })).toBeDefined();
});

test("the switch, the checkbox, the radio group, the tabs, the combobox, the tooltip and the progress bar render", () => {
  render(
    <>
      <Switch checked onCheckedChange={() => {}}>
        Probe switch
      </Switch>
      <Checkbox checked={false} onCheckedChange={() => {}}>
        Probe checkbox
      </Checkbox>
      <RadioGroup
        label="Probe radios"
        value="x"
        options={[
          { value: "x", label: "Radio X" },
          { value: "y", label: "Radio Y" },
        ]}
        onValueChange={() => {}}
      />
      <Tabs
        label="Probe tabs"
        value="one"
        tabs={[
          { value: "one", label: "Tab one", panel: <p>panel one</p> },
          { value: "two", label: "Tab two", panel: <p>panel two</p> },
        ]}
        onValueChange={() => {}}
      />
      <Combobox
        label="Probe combobox"
        options={[{ value: "c", label: "Choice" }]}
        value={null}
        onValueChange={() => {}}
      />
      <Tooltip text="Probe tip" trigger={<button type="button">Probe tooltip</button>} />
      <ProgressBar label="Probe progress" value={40} />
    </>,
  );
  expect(screen.getByRole("switch", { name: "Probe switch" })).toBeDefined();
  expect(screen.getByRole("checkbox", { name: "Probe checkbox" })).toBeDefined();
  expect(screen.getByRole("radiogroup", { name: "Probe radios" })).toBeDefined();
  expect(screen.getByRole("radio", { name: "Radio X" }).getAttribute("aria-checked")).toBe("true");
  expect(screen.getByRole("tab", { name: "Tab one" })).toBeDefined();
  expect(screen.getByText("panel one")).toBeDefined();
  expect(screen.getByRole("combobox", { name: "Probe combobox" })).toBeDefined();
  expect(screen.getByRole("button", { name: "Probe tooltip" })).toBeDefined();
  expect(screen.getByRole("progressbar", { name: "Probe progress" })).toBeDefined();
});

function AddToasts() {
  const toasts = useToasts();
  return (
    <button
      type="button"
      onClick={() => {
        toasts.success("Probe saved");
        toasts.error("Probe failed");
      }}
    >
      add
    </button>
  );
}

test("toasts render in the Notifications region: a success as a status, an error as an alert with Dismiss", async () => {
  render(
    <ToastProvider>
      <AddToasts />
      <ToastRegion />
    </ToastProvider>,
  );
  await act(async () => {
    await userEvent.click(screen.getByRole("button", { name: "add" }));
  });
  expect(screen.getByRole("region", { name: "Notifications" })).toBeDefined();
  expect((await screen.findByRole("status")).textContent).toContain("Probe saved");
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("Probe failed");
  expect(screen.getByRole("button", { name: "Dismiss" })).toBeDefined();
});
