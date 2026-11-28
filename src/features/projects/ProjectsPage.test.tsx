import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { mockIPC } from "@tauri-apps/api/mocks";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { useNavigation } from "../../lib/navigation";
import type { ProjectDetailsDto, ProjectDto } from "../../lib/types";
import { ProjectsPage } from "./ProjectsPage";

const project: ProjectDto = {
  id: "0b6f3a0e-5a41-4f0e-9d58-6a3f6f1f2a10",
  name: "verity",
  rootPath: "C:\\repos\\verity",
  defaultBranch: "main",
  createdAt: "2026-11-28T09:30:00+00:00",
};

const details: ProjectDetailsDto = {
  project,
  status: { currentBranch: "feat/ui", headCommit: "08b4f15c0ffee0c0ffee", isDirty: true },
  statusError: null,
};

function renderPage() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <ProjectsPage />
    </QueryClientProvider>,
  );
}

/** A fake backend: records calls and lets each test decide what the picker and `project_create` do. */
function backend(opts: { picked: string | null; create?: () => ProjectDto }) {
  const calls: string[] = [];
  let registered: ProjectDto[] = [];
  mockIPC((cmd) => {
    calls.push(cmd);
    switch (cmd) {
      case "project_list":
        return registered;
      case "project_pick_folder":
        return opts.picked;
      case "project_create": {
        const created = opts.create!();
        registered = [created];
        return created;
      }
      case "project_get":
        return details;
      case "task_list":
        return [];
    }
  });
  return calls;
}

beforeEach(() => {
  useNavigation.setState({ projectId: null, view: { kind: "dashboard" } });
});

describe("Add project", () => {
  it("shows the empty state when nothing is registered", async () => {
    backend({ picked: null });
    renderPage();
    expect(await screen.findByText(/add a local git repository/i)).toBeInTheDocument();
  });

  it("registers the picked folder and shows the project with its live Git state", async () => {
    const calls = backend({ picked: "C:\\repos\\verity", create: () => project });
    renderPage();

    await userEvent.click(await screen.findByRole("button", { name: /add project/i }));

    expect(await screen.findByRole("heading", { name: "verity" })).toBeInTheDocument();
    expect(await screen.findByText("feat/ui")).toBeInTheDocument();
    expect(screen.getByText("Uncommitted changes")).toBeInTheDocument();
    expect(calls).toContain("project_pick_folder");
    expect(calls).toContain("project_create");
  });

  it("does nothing when the person cancels the folder dialog", async () => {
    const calls = backend({ picked: null });
    renderPage();

    await userEvent.click(await screen.findByRole("button", { name: /add project/i }));

    expect(calls).toContain("project_pick_folder");
    expect(calls).not.toContain("project_create");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("shows a readable error when the folder is not a Git repository", async () => {
    backend({
      picked: "C:\\notes",
      create: () => {
        throw {
          code: "not_a_repository",
          message: "not a Git repository: C:\\notes",
          details: { path: "C:\\notes" },
        };
      },
    });
    renderPage();

    await userEvent.click(await screen.findByRole("button", { name: /add project/i }));

    expect(await screen.findByRole("alert")).toHaveTextContent("not a Git repository: C:\\notes");
  });
});
