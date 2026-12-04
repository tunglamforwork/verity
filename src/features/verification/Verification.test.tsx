import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import taskFixtures from "../../../contract/task.json";
import verificationFixtures from "../../../contract/verification.json";
import worktreeFixtures from "../../../contract/worktree.json";
import { useNavigation } from "../../lib/navigation";
import type { ProfileDto, RunDto, SuggestionDto, TaskDto, WorktreeDto } from "../../lib/types";
import { TaskDetail } from "../tasks/TaskDetail";
import { ProfilesView } from "./ProfilesView";

const task = taskFixtures.task as TaskDto;
const profile = verificationFixtures.profile as ProfileDto;
const worktree = worktreeFixtures.worktree as WorktreeDto;
const fixtureRun = verificationFixtures.run as RunDto;

/** The fixture run, still running its test check. */
const runningRun: RunDto = {
  ...fixtureRun,
  checks: [fixtureRun.checks[0], { ...fixtureRun.checks[1], status: "running", message: null, finishedAt: null }],
};

type Calls = { cmd: string; args: Record<string, unknown> }[];

function backend(opts: { worktrees?: WorktreeDto[]; runs?: RunDto[]; run?: () => RunDto } = {}) {
  const calls: Calls = [];
  let current = profile;
  mockIPC(
    (cmd, args) => {
      calls.push({ cmd, args: (args ?? {}) as Record<string, unknown> });
      switch (cmd) {
        case "task_get":
          return task;
        case "worktree_list":
          return opts.worktrees ?? [];
        case "profile_list":
          return [current];
        case "profile_approve":
          current = { ...current, commands: current.commands.map((c) => ({ ...c, approved: true })) };
          return current;
        case "verification_list":
          return opts.runs ?? [];
        case "verification_get":
          return opts.run?.() ?? runningRun;
        case "verification_start":
          return { verificationRunId: fixtureRun.id, status: "queued" };
        case "verification_cancel":
          return null;
        case "criterion_checks_list":
          return [];
      }
    },
    { shouldMockEvents: true },
  );
  return calls;
}

function client() {
  return new QueryClient({ defaultOptions: { queries: { retry: false } } });
}

function renderTab() {
  return render(
    <QueryClientProvider client={client()}>
      <TaskDetail taskId={task.id} tab="verification" projectRoot="C:\\repos\\verity" />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  useNavigation.setState({ projectId: task.projectId, view: { kind: "task", taskId: task.id }, history: [] });
});

describe("Verification tab", () => {
  it("shows unapproved commands exactly and runs only after approval", async () => {
    const calls = backend({ worktrees: [worktree] });
    renderTab();

    const run = await screen.findByRole("button", { name: /review and run/i });
    expect(screen.getByText(/1 command need your approval first/i)).toBeInTheDocument();
    await userEvent.click(run);

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByTestId("approval-program")).toHaveTextContent("node_modules\\.bin\\eslint.cmd");
    const args = within(dialog).getByRole("list", { name: "Arguments of Web lint" });
    expect(within(args).getAllByRole("listitem").map((li) => li.textContent)).toEqual(["."]);
    // The already-approved command is not up for approval again.
    expect(within(dialog).queryByText("pnpm test")).not.toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "verification_start")).toBe(false);

    await userEvent.click(within(dialog).getByRole("button", { name: /approve this command/i }));

    const approve = calls.find((c) => c.cmd === "profile_approve");
    expect(approve?.args.payload).toEqual({
      profileId: profile.id,
      approvals: [{ commandId: profile.commands[1].id, hash: profile.commands[1].hash }],
    });
    await screen.findByRole("button", { name: /^run checks$/i });
    const start = calls.find((c) => c.cmd === "verification_start");
    expect(start?.args.payload).toEqual({ taskId: task.id, profileId: profile.id, isolationMode: "worktree" });
  });

  it("warns that the project folder can interfere and needs a worktree for isolation", async () => {
    backend();
    renderTab();

    const worktreeChoice = await screen.findByRole("radio", { name: "Task worktree" });
    expect(worktreeChoice).toBeDisabled();
    expect(screen.getByRole("radio", { name: "Project folder" })).toBeChecked();
    expect(screen.getByText(/can interfere with work in progress/i)).toBeInTheDocument();
    expect(screen.getByText(/has no worktree/i)).toBeInTheDocument();
  });

  it("reconnects to a run in progress, streams its output and can cancel it", async () => {
    let run = runningRun;
    const calls = backend({ runs: [runningRun], run: () => run });
    renderTab();

    expect(await screen.findByText(/1 of 2 checks finished/)).toBeInTheDocument();
    const output = await screen.findByRole("log", { name: "Output" });
    expect(output).toHaveTextContent(/waiting for output/i);

    await act(() =>
      emit("verification:log", {
        verificationRunId: run.id,
        chunks: [
          { checkId: run.checks[1].id, stream: "stdout", text: "✓ login works\n" },
          { checkId: run.checks[1].id, stream: "stderr", text: "warning: slow\n" },
        ],
      }),
    );
    expect(output).toHaveTextContent("✓ login works");
    expect(output).toHaveTextContent("warning: slow");

    await userEvent.click(screen.getByRole("button", { name: /cancel run/i }));
    expect(calls.find((c) => c.cmd === "verification_cancel")?.args).toEqual({ runId: run.id });

    run = {
      ...run,
      status: "cancelled",
      error: "cancelled by the user",
      checks: [
        run.checks[0],
        {
          ...run.checks[1],
          status: "cancelled",
          message: "cancelled; the process tree was ended",
          output: { stdout: "✓ login works\n", stderr: "", stdoutBytes: 15, stderrBytes: 0, truncated: false },
        },
      ],
    };
    await act(() =>
      emit("verification:completed", {
        verificationRunId: run.id,
        taskId: task.id,
        status: "cancelled",
        passed: 1,
        failed: 0,
        timedOut: 0,
        skipped: 0,
        cancelled: 1,
      }),
    );
    expect(await screen.findByText("cancelled by the user")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /cancel run/i })).not.toBeInTheDocument();
  });
});

describe("Verification profiles", () => {
  it("fills the editor from a suggestion and saves arguments as an array", async () => {
    const calls: Calls = [];
    const suggestion: SuggestionDto = {
      name: "Default (pnpm)",
      sources: ["package.json scripts (pnpm)"],
      commands: [
        { name: "pnpm test", kind: "test", program: "pnpm", args: ["run", "test"], workingDir: null, timeoutSecs: 1800 },
      ],
    };
    mockIPC((cmd, args) => {
      calls.push({ cmd, args: (args ?? {}) as Record<string, unknown> });
      switch (cmd) {
        case "profile_list":
          return [];
        case "profile_suggest":
          return suggestion;
        case "profile_create": {
          const req = (args as { payload: { name: string; commands: SuggestionDto["commands"] } }).payload;
          return {
            ...profile,
            name: req.name,
            commands: req.commands.map((c, i) => ({ ...c, id: `c-${i}`, hash: "h", approved: false, approvedAt: null })),
          };
        }
      }
    });
    render(
      <QueryClientProvider client={client()}>
        <ProfilesView projectId={task.projectId} />
      </QueryClientProvider>,
    );

    await userEvent.click(await screen.findByRole("button", { name: /suggest from repository/i }));
    expect(await screen.findByText(/Nothing has run/)).toBeInTheDocument();
    expect(screen.getByLabelText("Name")).toHaveValue("Default (pnpm)");

    const argsBox = screen.getByLabelText(/arguments, one per line/i);
    expect(argsBox).toHaveValue("run\ntest");
    await userEvent.type(argsBox, "\n--grep\nlogin flow");
    await userEvent.click(screen.getByRole("button", { name: /save profile/i }));

    const create = calls.find((c) => c.cmd === "profile_create");
    expect(create?.args.payload).toEqual({
      projectId: task.projectId,
      name: "Default (pnpm)",
      commands: [
        {
          name: "pnpm test",
          kind: "test",
          program: "pnpm",
          args: ["run", "test", "--grep", "login flow"],
          workingDir: null,
          timeoutSecs: 1800,
        },
      ],
    });
  });
});
