import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { mockIPC } from "@tauri-apps/api/mocks";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import criteriaFixtures from "../../../contract/criteria.json";
import taskFixtures from "../../../contract/task.json";
import verificationFixtures from "../../../contract/verification.json";
import { useNavigation } from "../../lib/navigation";
import type { CriterionChecksDto, ProfileDto, RunDto, RunEvaluationDto, TaskDto } from "../../lib/types";
import { TaskDetail } from "../tasks/TaskDetail";

const task = taskFixtures.task as TaskDto;
const profile = verificationFixtures.profile as ProfileDto;
const fixtureRun = verificationFixtures.run as RunDto;
const evaluation = criteriaFixtures.evaluation as RunEvaluationDto;
const checksList = criteriaFixtures.checksList as CriterionChecksDto[];

const finishedRun: RunDto = {
  ...fixtureRun,
  status: "completed",
  finishedAt: "2026-11-29T09:10:00+00:00",
  checks: fixtureRun.checks.map((c) => ({ ...c, status: "passed" })),
};

type Calls = { cmd: string; args: Record<string, unknown> }[];

function backend(runs: RunDto[]) {
  const calls: Calls = [];
  mockIPC(
    (cmd, args) => {
      calls.push({ cmd, args: (args ?? {}) as Record<string, unknown> });
      switch (cmd) {
        case "task_get":
          return task;
        case "worktree_list":
          return [];
        case "profile_list":
          return [profile];
        case "verification_list":
          return runs;
        case "verification_get":
          return runs[0];
        case "criterion_checks_list":
          return checksList;
        case "criterion_checks_set": {
          const p = (args as { payload: CriterionChecksDto }).payload;
          return { criterionId: p.criterionId, targets: p.targets };
        }
        case "verification_evaluate":
          return evaluation;
        case "criterion_review":
          return { ...criteriaFixtures.review };
      }
    },
    { shouldMockEvents: true },
  );
  return calls;
}

function renderTab() {
  return render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <TaskDetail taskId={task.id} tab="verification" projectRoot="C:\\repos\\verity" />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  useNavigation.setState({ projectId: task.projectId, view: { kind: "task", taskId: task.id }, history: [] });
});

describe("Acceptance criteria against a run", () => {
  it("shows the verdict and why each criterion has its status", async () => {
    const calls = backend([finishedRun]);
    renderTab();

    expect(await screen.findByTestId("verdict")).toHaveTextContent("Not verified");
    expect(calls.find((c) => c.cmd === "verification_evaluate")?.args).toEqual({ runId: finishedRun.id });

    const list = screen.getByRole("list", { name: "Criteria" });
    const [first, second] = within(list).getAllByRole("listitem", { name: /^Criterion/ });
    expect(within(first).getByText("Inconclusive")).toBeInTheDocument();
    expect(within(first).getByText(/stored evidence changed or went missing/)).toBeInTheDocument();
    expect(within(first).getByText("not in this run")).toBeInTheDocument();
    expect(within(first).getByText("evidence changed")).toBeInTheDocument();

    expect(within(second).getByText("Failed")).toBeInTheDocument();
    expect(within(second).getByText("A reviewer marked it failed.")).toBeInTheDocument();
    expect(within(second).getByText(/expires after 1 minute/)).toBeInTheDocument();
  });

  it("does not evaluate a run that is still going", async () => {
    const calls = backend([fixtureRun]);
    renderTab();
    expect(await screen.findByText(/results appear when the selected run finishes/i)).toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "verification_evaluate")).toBe(false);
    expect(screen.queryByRole("button", { name: /^review( again)?$/i })).not.toBeInTheDocument();
  });

  it("maps checks to a criterion only as the user picks them", async () => {
    const calls = backend([]);
    renderTab();

    const list = await screen.findByRole("list", { name: "Criteria" });
    const second = within(list).getAllByRole("listitem", { name: /^Criterion/ })[1];
    expect(within(second).getByText("none mapped")).toBeInTheDocument();
    await userEvent.click(within(second).getByRole("button", { name: /map checks/i }));

    const dialog = await screen.findByRole("dialog");
    await userEvent.click(within(dialog).getByRole("checkbox", { name: "Web lint" }));
    await userEvent.click(within(dialog).getByRole("checkbox", { name: "Changed files" }));
    await userEvent.click(within(dialog).getByRole("button", { name: /save mapping/i }));

    const set = calls.find((c) => c.cmd === "criterion_checks_set");
    expect(set?.args.payload).toEqual({
      taskId: task.id,
      criterionId: task.criteria[1].id,
      targets: [
        { type: "command", commandId: profile.commands[1].id },
        { type: "builtin", kind: "changed_files" },
      ],
    });
  });

  it("needs a decision and a note before saving a review", async () => {
    const calls = backend([finishedRun]);
    renderTab();

    await screen.findByTestId("verdict");
    const first = within(screen.getByRole("list", { name: "Criteria" })).getAllByRole("listitem", {
      name: /^Criterion/,
    })[0];
    await userEvent.click(within(first).getByRole("button", { name: /^review$/i }));

    const dialog = await screen.findByRole("dialog");
    const save = within(dialog).getByRole("button", { name: /save review/i });
    expect(save).toBeDisabled();
    await userEvent.click(within(dialog).getByRole("radio", { name: "Passed" }));
    expect(save).toBeDisabled();
    await userEvent.type(within(dialog).getByLabelText(/what did you check/i), "   ");
    expect(save).toBeDisabled();
    await userEvent.type(within(dialog).getByLabelText(/what did you check/i), "Ran the reset flow by hand");
    await userEvent.click(save);

    expect(calls.find((c) => c.cmd === "criterion_review")?.args.payload).toEqual({
      runId: finishedRun.id,
      criterionId: task.criteria[0].id,
      outcome: "passed",
      note: "   Ran the reset flow by hand",
    });
  });
});
