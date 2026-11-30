import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { mockIPC } from "@tauri-apps/api/mocks";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import taskFixtures from "../../../contract/task.json";
import { useNavigation } from "../../lib/navigation";
import type { CreateTaskRequest, TaskDto } from "../../lib/types";
import { TaskForm } from "./TaskForm";

const created = { ...(taskFixtures.task as TaskDto), status: "draft" } as TaskDto;

function setup(fail?: { code: string; message: string }) {
  const requests: CreateTaskRequest[] = [];
  mockIPC((cmd, args) => {
    if (cmd === "task_create") {
      requests.push((args as { payload: CreateTaskRequest }).payload);
      if (fail) throw fail;
      return created;
    }
    if (cmd === "task_list") return [created];
  });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <TaskForm projectId={created.projectId} />
    </QueryClientProvider>,
  );
  return requests;
}

beforeEach(() => {
  useNavigation.setState({
    projectId: created.projectId,
    view: { kind: "new-task" },
    history: [{ kind: "dashboard" }],
  });
});

describe("Create task form", () => {
  it("needs a title before it can be submitted", () => {
    setup();
    expect(screen.getByRole("button", { name: "Create task" })).toBeDisabled();
  });

  it("sends the criteria in order, skips blank rows, and opens the new task", async () => {
    const requests = setup();
    const user = userEvent.setup();

    await user.type(screen.getByLabelText("Title"), "Add login");
    await user.type(screen.getByLabelText("Criterion 1"), "Users can sign in");
    await user.click(screen.getByRole("combobox", { name: "Verification method for criterion 1" }));
    await user.click(await screen.findByRole("option", { name: "Evidence required" }));
    await user.click(screen.getByRole("button", { name: /add criterion/i }));
    await user.click(screen.getByRole("button", { name: /add criterion/i }));
    await user.type(screen.getByLabelText("Criterion 3"), "Lint passes");
    await user.click(screen.getByRole("button", { name: "Create task" }));

    expect(requests).toEqual([
      {
        projectId: created.projectId,
        title: "Add login",
        description: "",
        criteria: [
          { id: undefined, description: "Users can sign in", verificationMethod: "evidence_required" },
          { id: undefined, description: "Lint passes", verificationMethod: "automated" },
        ],
      },
    ]);
    // The form is replaced by the task, so Back returns to the dashboard.
    expect(useNavigation.getState().view).toEqual({ kind: "task", taskId: created.id });
    expect(useNavigation.getState().history).toEqual([{ kind: "dashboard" }]);
  });

  it("splits a pasted list into one criterion per item", async () => {
    const requests = setup();
    const user = userEvent.setup();
    await user.type(screen.getByLabelText("Title"), "Returns");
    await user.click(screen.getByLabelText("Criterion 1"));
    await user.paste(
      "1. Users can return contributions.\n2. Users can view documentation\nto start a return.\n3. AML checks run.",
    );

    expect(screen.getByLabelText("Criterion 1")).toHaveValue("Users can return contributions.");
    expect(screen.getByLabelText("Criterion 2")).toHaveValue(
      "Users can view documentation to start a return.",
    );
    expect(screen.getByLabelText("Criterion 3")).toHaveValue("AML checks run.");
    expect(screen.queryByLabelText("Criterion 4")).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Create task" }));
    expect(requests[0].criteria.map((c) => c.description)).toEqual([
      "Users can return contributions.",
      "Users can view documentation to start a return.",
      "AML checks run.",
    ]);
  });

  it("leaves a single-line paste alone", async () => {
    setup();
    const user = userEvent.setup();
    await user.click(screen.getByLabelText("Criterion 1"));
    await user.paste("3. Just one");
    expect(screen.getByLabelText("Criterion 1")).toHaveValue("3. Just one");
    expect(screen.queryByLabelText("Criterion 2")).not.toBeInTheDocument();
  });

  it("saves with Ctrl+Enter", async () => {
    const requests = setup();
    const user = userEvent.setup();
    await user.type(screen.getByLabelText("Title"), "Add login{Control>}{Enter}{/Control}");
    expect(requests).toHaveLength(1);
  });

  it("shows the backend's message when creating fails", async () => {
    setup({ code: "invalid_input", message: "title is too long" });
    const user = userEvent.setup();
    await user.type(screen.getByLabelText("Title"), "x");
    await user.click(screen.getByRole("button", { name: "Create task" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("title is too long");
    expect(useNavigation.getState().view).toEqual({ kind: "new-task" });
  });
});
