import { FolderGit2, GitBranch, Plus, ShieldCheck, TriangleAlert } from "lucide-react";
import { errorMessage, type ProjectDetailsDto } from "../../lib/ipc";
import { useNavigation } from "../../lib/navigation";
import { TaskDashboard } from "../tasks/TaskDashboard";
import { TaskDetail } from "../tasks/TaskDetail";
import { EditTask } from "../tasks/EditTask";
import { TaskForm } from "../tasks/TaskForm";
import { useAddProject, useProjectDetails, useProjects } from "./api";

export function ProjectsPage() {
  const projects = useProjects();
  const add = useAddProject();
  const selectedId = useNavigation((s) => s.projectId);
  const setSelectedId = useNavigation((s) => s.selectProject);

  const list = projects.data ?? [];
  // Fall back to the first project when nothing (or a stale id) is selected.
  const activeId = list.find((p) => p.id === selectedId)?.id ?? list[0]?.id ?? null;

  return (
    <div className="flex h-screen bg-zinc-950 text-zinc-100">
      <aside className="flex w-72 shrink-0 flex-col border-r border-zinc-800">
        <header className="flex items-center gap-2 px-4 py-4">
          <ShieldCheck className="size-5 text-emerald-400" />
          <span className="font-semibold tracking-tight">Verity</span>
        </header>

        <div className="px-3 pb-3">
          <button
            type="button"
            onClick={() =>
              add.mutate(undefined, { onSuccess: (p) => p && setSelectedId(p.id) })
            }
            disabled={add.isPending}
            className="flex w-full items-center justify-center gap-2 rounded-md bg-emerald-500 px-3 py-2 text-sm font-medium text-zinc-950 hover:bg-emerald-400 disabled:opacity-60"
          >
            <Plus className="size-4" />
            Add project
          </button>
          {add.isError && (
            <p role="alert" className="mt-2 text-xs text-red-400">
              {errorMessage(add.error)}
            </p>
          )}
        </div>

        <nav className="flex-1 overflow-y-auto px-2 pb-2" aria-label="Projects">
          {projects.isError && (
            <p role="alert" className="px-2 text-xs text-red-400">
              {errorMessage(projects.error)}
            </p>
          )}
          {list.map((p) => (
            <button
              key={p.id}
              type="button"
              onClick={() => setSelectedId(p.id)}
              aria-current={p.id === activeId}
              className={`flex w-full items-center gap-2 rounded-md px-2 py-2 text-left text-sm ${
                p.id === activeId ? "bg-zinc-800" : "hover:bg-zinc-900"
              }`}
            >
              <FolderGit2 className="size-4 shrink-0 text-zinc-400" />
              <span className="truncate">{p.name}</span>
            </button>
          ))}
        </nav>
      </aside>

      <main className="flex-1 overflow-y-auto p-8">
        {projects.isPending ? (
          <p className="text-zinc-400">Loading…</p>
        ) : activeId ? (
          <ProjectDetails id={activeId} />
        ) : (
          <EmptyState />
        )}
      </main>
    </div>
  );
}

function EmptyState() {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-3 text-center">
      <ShieldCheck className="size-12 text-emerald-400" />
      <h1 className="text-3xl font-semibold tracking-tight">Verity</h1>
      <p className="text-zinc-400">Don't trust the claim. Verify the work.</p>
      <p className="mt-4 text-sm text-zinc-500">
        Add a local Git repository to get started.
      </p>
    </div>
  );
}

function ProjectDetails({ id }: { id: string }) {
  const details = useProjectDetails(id);
  const view = useNavigation((s) => s.view);

  if (details.isPending) return <p className="text-zinc-400">Loading…</p>;
  if (details.isError) {
    return (
      <p role="alert" className="text-red-400">
        {errorMessage(details.error)}
      </p>
    );
  }

  const { project, status, statusError } = details.data;
  return (
    <div className="max-w-3xl">
      <h1 className="text-2xl font-semibold tracking-tight">{project.name}</h1>
      <p className="mt-1 break-all font-mono text-sm text-zinc-400">{project.rootPath}</p>

      {view.kind === "dashboard" ? (
        <>
          <RepositoryStatus
            defaultBranch={project.defaultBranch}
            createdAt={project.createdAt}
            status={status}
            statusError={statusError}
          />
          <div className="mt-10">
            <TaskDashboard projectId={project.id} />
          </div>
        </>
      ) : (
        <div className="mt-8">
          {view.kind === "new-task" && <TaskForm projectId={project.id} />}
          {view.kind === "task" && <TaskDetail key={view.taskId} taskId={view.taskId} />}
          {view.kind === "edit-task" && <EditTask key={view.taskId} taskId={view.taskId} />}
        </div>
      )}
    </div>
  );
}

function RepositoryStatus({
  defaultBranch,
  createdAt,
  status,
  statusError,
}: Pick<ProjectDetailsDto["project"], "defaultBranch" | "createdAt"> &
  Pick<ProjectDetailsDto, "status" | "statusError">) {
  return (
    <>
      {statusError && (
        <div
          role="alert"
          className="mt-6 flex gap-2 rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-sm text-amber-300"
        >
          <TriangleAlert className="mt-0.5 size-4 shrink-0" />
          <span>{statusError}</span>
        </div>
      )}

      <dl className="mt-6 grid grid-cols-[10rem_1fr] gap-y-3 text-sm">
        <dt className="text-zinc-500">Default branch</dt>
        <dd>{defaultBranch ?? "—"}</dd>
        {status && (
          <>
            <dt className="text-zinc-500">Current branch</dt>
            <dd className="flex items-center gap-1.5">
              <GitBranch className="size-4 text-zinc-400" />
              {status.currentBranch ?? "detached HEAD"}
            </dd>
            <dt className="text-zinc-500">HEAD</dt>
            <dd className="font-mono">
              {status.headCommit ? status.headCommit.slice(0, 10) : "no commits yet"}
            </dd>
            <dt className="text-zinc-500">Working tree</dt>
            <dd className={status.isDirty ? "text-amber-300" : "text-emerald-400"}>
              {status.isDirty ? "Uncommitted changes" : "Clean"}
            </dd>
          </>
        )}
        <dt className="text-zinc-500">Registered</dt>
        <dd>{new Date(createdAt).toLocaleString()}</dd>
      </dl>
    </>
  );
}
