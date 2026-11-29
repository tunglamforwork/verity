import { describe, expect, it } from "vitest";
import commands from "../../contract/commands.json";
import errorCodes from "../../contract/error-codes.json";
import errorFixture from "../../contract/error.json";
import eventsFixture from "../../contract/events.json";
import taskFixture from "../../contract/task.json";
import {
  COMMANDS,
  CRITERION_STATUSES,
  ERROR_CODES,
  EVENTS,
  TASK_STATUSES,
  VERIFICATION_METHODS,
} from "./types";

// Runtime half of the IPC contract check. The DTO shapes are checked at compile
// time by `contract.check.ts`; these lists and enum values cannot be, because
// JSON does not carry literal types. Rust asserts the same files in
// `src-tauri/src/contract.rs`.
describe("IPC contract", () => {
  it("lists exactly the commands the backend registers", () => {
    expect([...COMMANDS].sort()).toEqual([...commands].sort());
  });

  it("lists exactly the events the backend emits", () => {
    expect([...EVENTS].sort()).toEqual([...eventsFixture.names].sort());
  });

  it("lists exactly the error codes the backend can return", () => {
    expect([...ERROR_CODES].sort()).toEqual([...errorCodes].sort());
  });

  it("only uses known error codes in the error fixtures", () => {
    expect(ERROR_CODES).toContain(errorFixture.withDetails.code);
    expect(ERROR_CODES).toContain(errorFixture.withoutDetails.code);
  });

  it("only uses known enum values in the task fixtures", () => {
    const { task, createRequest, updateRequest } = taskFixture;
    expect(TASK_STATUSES).toContain(task.status);
    for (const c of task.criteria) {
      expect(VERIFICATION_METHODS).toContain(c.verificationMethod);
      expect(CRITERION_STATUSES).toContain(c.status);
    }
    for (const c of [...createRequest.criteria, ...updateRequest.criteria]) {
      expect(VERIFICATION_METHODS).toContain(c.verificationMethod);
    }
  });
});
