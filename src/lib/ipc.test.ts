import { mockIPC } from "@tauri-apps/api/mocks";
import { describe, expect, it } from "vitest";
import { IpcError, errorMessage, ipc, toIpcError } from "./ipc";

describe("ipc", () => {
  it("sends arguments under the names the Rust commands declare", async () => {
    const calls: Array<[string, unknown]> = [];
    mockIPC((cmd, payload) => {
      calls.push([cmd, payload]);
      return null;
    });

    await ipc.createProject({ path: "C:\\repos\\v", name: "v" });
    await ipc.getProject("p1");
    await ipc.listProjects();
    await ipc.pickFolder();
    await ipc.listTasks("p1");
    await ipc.startTask("t1");

    expect(calls).toEqual([
      ["project_create", { payload: { path: "C:\\repos\\v", name: "v" } }],
      ["project_get", { projectId: "p1" }],
      ["project_list", {}],
      ["project_pick_folder", {}],
      ["task_list", { projectId: "p1" }],
      ["task_start", { taskId: "t1" }],
    ]);
  });

  it("returns the backend value on success", async () => {
    mockIPC(() => "C:\\repos\\v");
    await expect(ipc.pickFolder()).resolves.toBe("C:\\repos\\v");
  });

  it("turns a backend error into an IpcError with code, message and details", async () => {
    mockIPC(() => {
      throw {
        code: "not_a_repository",
        message: "not a Git repository: C:\\x",
        details: { path: "C:\\x" },
      };
    });

    const error = await ipc.createProject({ path: "C:\\x" }).catch((e: unknown) => e);

    expect(error).toBeInstanceOf(IpcError);
    expect(error).toMatchObject({
      code: "not_a_repository",
      message: "not a Git repository: C:\\x",
      details: { path: "C:\\x" },
    });
  });
});

describe("toIpcError", () => {
  it("keeps the message but not the code when the backend sends an unknown code", () => {
    const error = toIpcError({ code: "from_the_future", message: "Newer backend." });
    expect(error.code).toBe("unknown");
    expect(error.message).toBe("Newer backend.");
  });

  it("accepts the plain string Tauri rejects with for argument errors", () => {
    const error = toIpcError("invalid args `payload` for command `project_create`");
    expect(error.code).toBe("unknown");
    expect(error.message).toContain("invalid args");
  });

  it("reports an unavailable backend when there is no Tauri bridge", () => {
    // A plain browser has no bridge at all.
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
    const error = toIpcError(
      new TypeError("Cannot read properties of undefined (reading 'invoke')"),
    );
    expect(error.code).toBe("unavailable");
    expect(error.message).toMatch(/pnpm tauri dev/);
  });

  it("passes an IpcError through untouched", () => {
    const original = new IpcError("internal", "boom");
    expect(toIpcError(original)).toBe(original);
  });
});

describe("errorMessage", () => {
  it("returns the readable message for anything a command can reject with", () => {
    expect(errorMessage({ code: "invalid_input", message: "Title is required." })).toBe(
      "Title is required.",
    );
    expect(errorMessage("plain string")).toBe("plain string");
  });
});
