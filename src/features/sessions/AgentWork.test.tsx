import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import sessionFixtures from "../../../contract/session.json";
import taskFixtures from "../../../contract/task.json";
import { useNavigation } from "../../lib/navigation";
import type { ChangeSetDto, SessionDto, TaskDto, WorktreeDto } from "../../lib/types";
import { TaskDetail } from "../tasks/TaskDetail";

const task = taskFixtures.task as TaskDto;
const ROOT = "C:\\repos\\verity";

/** Running, linked by hand in the project folder: low attribution. */
const lowSession: SessionDto = {
  ...(sessionFixtures.manualSession as SessionDto),
  status: "running",
  endedAt: null,
  workingDirectory: ROOT,
};

const changeSet: ChangeSetDto = {
  ...(sessionFixtures.changeSet as ChangeSetDto),
  sessionId: lowSession.id,
  files: [{ path: "src/login.rs", oldPath: null, kind: "modified", additions: 1, deletions: 1 }],
};

const PATCH = [
  "diff --git a/src/login.rs b/src/login.rs",
  "--- a/src/login.rs",
  "+++ b/src/login.rs",
  "@@ -1,2 +1,2 @@",
  " fn login() {",
  "-    todo!()",
  "+    check_password()",
  "",
].join("\n");

function backend(opts: { sessions?: SessionDto[]; worktrees?: WorktreeDto[] } = {}) {
  const calls: { cmd: string; args: unknown }[] = [];
  let sets: ChangeSetDto[] = [changeSet];
  mockIPC(
    (cmd, args) => {
      calls.push({ cmd, args });
      switch (cmd) {
        case "task_get":
          return task;
        case "worktree_list":
          return opts.worktrees ?? [];
        case "agent_session_list":
          return opts.sessions ?? [lowSession];
        case "change_set_list":
          return sets;
        case "change_set_diff":
          return PATCH;
        case "change_set_capture": {
          const fresh = { ...changeSet, id: "c5e70000-0000-4000-8000-000000000009", capturedAt: "2026-11-28T10:45:00+00:00" };
          sets = [fresh, ...sets];
          return fresh;
        }
      }
    },
    { shouldMockEvents: true },
  );
  return calls;
}

function renderTask(tab: "overview" | "work") {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <TaskDetail taskId={task.id} tab={tab} projectRoot={ROOT} />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  useNavigation.setState({ projectId: task.projectId, view: { kind: "task", taskId: task.id }, history: [] });
});

describe("Task overview", () => {
  it("shows the baseline and warns that a dirty start predates the task", async () => {
    backend();
    renderTask("overview");

    const baseline = await screen.findByRole("region", { name: "Baseline" });
    expect(within(baseline).getByText("08b4f15c0f")).toBeInTheDocument();
    expect(within(baseline).getByRole("note")).toHaveTextContent(/predate the task/i);
  });
});

describe("Agent work", () => {
  it("never shows a low-attribution session as more certain than it is", async () => {
    backend();
    renderTask("work");

    const note = await screen.findByRole("note");
    expect(note).toHaveTextContent("Low attribution");
    expect(note).toHaveTextContent(/may not all come from the agent/i);
    // Without a worktree the screen says why attribution is low and offers one.
    expect(screen.getByText("No worktree for this task")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Create worktree" })).toBeInTheDocument();
  });

  it("shows the captured files and the selected file's diff", async () => {
    backend();
    renderTask("work");

    const files = await screen.findByRole("listbox", { name: "Changed files" });
    expect(within(files).getByRole("option", { selected: true })).toHaveTextContent("login.rs");
    expect(await screen.findByText("check_password()")).toBeInTheDocument();
    expect(screen.getByText("todo!()")).toBeInTheDocument();
  });

  it("says when the watcher saw changes that are not captured yet, until a capture", async () => {
    const calls = backend();
    renderTask("work");
    await screen.findByRole("listbox", { name: "Changed files" });

    await act(() =>
      emit("project:changes_detected", {
        projectId: task.projectId,
        root: "c:/repos/verity",
        paths: ["src/login.rs", "src/new.rs"],
        totalChanged: 2,
        truncated: false,
      }),
    );
    expect(await screen.findByText(/saw 2 files change since the last capture/i)).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: /capture changes/i }));

    expect(calls.some((c) => c.cmd === "change_set_capture")).toBe(true);
    // The new capture joins the timeline and is the one shown.
    const timeline = await screen.findByRole("list", { name: "Captures" });
    await within(timeline).findAllByRole("button").then((stops) => expect(stops).toHaveLength(2));
    expect(within(timeline).getAllByRole("button")[1]).toHaveAttribute("aria-pressed", "true");
    expect(screen.queryByText(/since the last capture/i)).not.toBeInTheDocument();
  });

  it("shows high attribution for a session in the task's worktree", async () => {
    const worktree: WorktreeDto = {
      taskId: task.id,
      path: "C:\\Users\\me\\AppData\\Local\\Verity\\worktrees\\7d0f9a521a64",
      branch: "verity/task-7d0f9a521a64",
      createdAt: "2026-11-28T10:05:00+00:00",
      missing: false,
    };
    backend({ worktrees: [worktree], sessions: [sessionFixtures.session as SessionDto] });
    renderTask("work");

    expect(await screen.findByText("verity/task-7d0f9a521a64")).toBeInTheDocument();
    const session = await screen.findByRole("article", { name: /claude code session/i });
    expect(within(session).getByText("High attribution")).toBeInTheDocument();
    expect(within(session).queryByText("Low attribution")).not.toBeInTheDocument();
  });

  it("asks for a started task before any agent work", async () => {
    mockIPC((cmd) => (cmd === "task_get" ? { ...task, status: "draft", baseline: null } : []));
    renderTask("work");
    expect(await screen.findByText(/start the task before an agent works on it/i)).toBeInTheDocument();
  });
});
