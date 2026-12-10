import { expect, test } from "vitest";
import { ENUMS } from "../src/data/contract.gen";
import * as registry from "../src/form/registry";

test("AC-AFORM-01 the field registry holds exactly one frozen component per field type", () => {
  const { fieldRegistry } = registry;
  expect(Object.keys(fieldRegistry).sort()).toEqual([...ENUMS.field_type].sort());
  expect(Object.keys(fieldRegistry)).toHaveLength(14);
  expect(Object.isFrozen(fieldRegistry)).toBe(true);
  for (const component of Object.values(fieldRegistry)) expect(typeof component).toBe("function");
  expect(Object.keys(registry)).toEqual(["fieldRegistry"]);
});
