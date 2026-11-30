import { describe, expect, it } from "vitest";
import { splitCriteria } from "./splitCriteria";

describe("splitCriteria", () => {
  it("splits a numbered list and strips the numbers", () => {
    expect(splitCriteria("1. First thing\n2. Second thing\n3. Third thing")).toEqual([
      "First thing",
      "Second thing",
      "Third thing",
    ]);
  });

  it("joins wrapped lines onto the item they belong to", () => {
    const text = [
      "4. The system supports generation of a letter to inform relevant parties of the",
      "returned contribution, including details of the return and reason.",
      "5. The system supports checks for AML compliance.",
      "8. The system must support the member via a permitted user to regret actions restricted by PBL",
      "§22.",
    ].join("\n");
    expect(splitCriteria(text)).toEqual([
      "The system supports generation of a letter to inform relevant parties of the returned contribution, including details of the return and reason.",
      "The system supports checks for AML compliance.",
      "The system must support the member via a permitted user to regret actions restricted by PBL §22.",
    ]);
  });

  it("ignores blank lines and Windows line endings", () => {
    expect(splitCriteria("1) One\r\n\r\n2) Two\r\n")).toEqual(["One", "Two"]);
  });

  it("handles bullets", () => {
    expect(splitCriteria("- One\n• Two\n* Three")).toEqual(["One", "Two", "Three"]);
  });

  it("treats each line as an item when there are no markers", () => {
    expect(splitCriteria("One\nTwo")).toEqual(["One", "Two"]);
  });

  it("keeps numbers that are part of the text", () => {
    expect(splitCriteria("1. Reports comply with §22\n2. Handles 2.5% fees")).toEqual([
      "Reports comply with §22",
      "Handles 2.5% fees",
    ]);
  });

  it("returns a single item for single-line text", () => {
    expect(splitCriteria("Just one criterion")).toEqual(["Just one criterion"]);
  });
});
