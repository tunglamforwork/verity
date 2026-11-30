import {
  ArrowLeft,
  ChevronRight,
  FolderGit2,
  GitBranch,
  ListChecks,
  Plus,
  ShieldCheck,
  TriangleAlert,
} from "lucide-react";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { errorMessage, type ProjectDetailsDto } from "../../lib/ipc";
import { shortCommit } from "../../lib/format";
import { useNavigation, type View } from "../../lib/navigation";
import { useGlobalShortcuts } from "../../lib/shortcuts";
import { TaskDashboard } from "../tasks/TaskDashboard";
import { TaskDetail } from "../tasks/TaskDetail";
import { EditTask } from "../tasks/EditTask";
import { TaskForm } from "../tasks/TaskForm";
import { useTask } from "../tasks/api";
import { ProfilesView } from "../verification/ProfilesView";
import { useAddProject, useProjectDetails, useProjects } from "./api";

/**
 * The application window: projects sidebar, a toolbar with Back and the
 * breadcrumb, the content pane (the only part that scrolls), and a status bar
 * with the selected repository's live Git state.
 */
export function ProjectsPage() {
  const projects = useProjects();
  const add = useAddProject();
  const selectedId = useNavigation((s) => s.projectId);
  const selectProject = useNavigation((s) => s.selectProject);

  const list = projects.data ?? [];
  // Fall back to the first project when nothing (or a stale id) is selected.
  const activeId = list.find((p) => p.id === selectedId)?.id ?? list[0]?.id ?? null;
  useGlobalShortcuts(activeId !== null);

  return (
    <div className="grid h-screen grid-cols-[15rem_minmax(0,1fr)] grid-rows-[1fr_auto]">
      <aside className="row-span-2 flex min-h-0 flex-col border-r bg-chrome">
        <header className="flex h-12 items-center gap-2 px-4">
          <ShieldCheck className="size-[18px] text-seal" aria-hidden />
          <span className="font-display text-subhead font-semibold">Verity</span>
        </header>

        <p id="projects-label" className="px-4 pt-2 pb-1.5 text-caption text-muted-foreground">
          Projects
        </p>
        <nav className="min-h-0 flex-1 overflow-y-auto px-2" aria-labelledby="projects-label">
          {projects.isPending && (
            <div className="grid gap-1.5 px-2">
              <Skeleton className="h-6" />
              <Skeleton className="h-6 w-3/4" />
            </div>
          )}
          {projects.isError && (
            <p role="alert" className="px-2 text-caption text-refuted">
              {errorMessage(projects.error)}
            </p>
          )}
          <ul className="grid gap-px">
            {list.map((p) => {
              const active = p.id === activeId;
              return (
                <li key={p.id}>
                  <button
                    type="button"
                    onClick={() => selectProject(p.id)}
                    aria-current={active}
                    title={p.rootPath}
                    className={cn(
                      "relative flex h-8 w-full items-center gap-2 rounded-[4px] pr-2 pl-3 text-left",
                      active ? "bg-sidebar-accent text-foreground" : "text-foreground/80 hover:bg-sidebar-accent/60",
                    )}
                  >
                    {active && <span aria-hidden className="absolute inset-y-1.5 left-0 w-[3px] rounded-full bg-seal" />}
                    <FolderGit2 className={cn("size-4 shrink-0", active ? "text-seal" : "text-muted-foreground")} />
                    <span className="truncate">{p.name}</span>
                  </button>
                </li>
              );
            })}
          </ul>
        </nav>

        <div className="border-t p-3">
          <Button
            variant="outline"
            className="w-full justify-start"
            onClick={() => add.mutate(undefined, { onSuccess: (p) => p && selectProject(p.id) })}
            disabled={add.isPending}
          >
            <Plus />
            Add project
          </Button>
          {add.isError && (
            <p role="alert" className="mt-2 text-caption text-refuted">
              {errorMessage(add.error)}
            </p>
          )}
        </div>
      </aside>

      {projects.isPending ? (
        <main className="p-8" />
      ) : activeId ? (
        <ProjectWorkspace id={activeId} />
      ) : (
        <>
          <main className="overflow-y-auto">
            <EmptyState />
          </main>
          <footer className="h-6 border-t bg-chrome" />
        </>
      )}
    </div>
  );
}

function EmptyState() {
  return (
    <div className="flex h-full flex-col items-center justify-center px-8 text-center">
      <div className="hatch mb-6 grid size-16 place-items-center rounded-lg border text-seal">
        <ShieldCheck className="size-7" />
      </div>
      <h1 className="font-display text-display font-semibold">Check the work, not the claim</h1>
      <p className="mt-2 max-w-md text-muted-foreground">
        Verity records what a task must achieve, watches what a coding agent changes, and keeps the evidence on
        this computer.
      </p>
      <p className="mt-6 text-foreground">Add a local Git repository to get started.</p>
      <p className="mt-1 text-caption text-muted-foreground">Use Add project at the bottom of the sidebar.</p>
    </div>
  );
}

function ProjectWorkspace({ id }: { id: string }) {
  const details = useProjectDetails(id);
  const view = useNavigation((s) => s.view);

  return (
    <>
      <div className="flex min-h-0 flex-col">
        <Toolbar projectName={details.data?.project.name ?? ""} view={view} />
        <main className="min-h-0 flex-1 overflow-y-auto">
          <div className="mx-auto max-w-6xl px-8 py-6">
            {details.isPending ? (
              <div className="grid gap-3">
                <Skeleton className="h-8 w-1/3" />
                <Skeleton className="h-4 w-1/2" />
              </div>
            ) : details.isError ? (
              <p role="alert" className="text-refuted">
                {errorMessage(details.error)}
              </p>
            ) : (
              <Content details={details.data} view={view} />
            )}
          </div>
        </main>
      </div>
      <StatusBar details={details.data ?? null} />
    </>
  );
}

function Content({ details, view }: { details: ProjectDetailsDto; view: View }) {
  const { project, statusError } = details;
  switch (view.kind) {
    case "dashboard":
      return (
        <div className="grid grid-cols-[minmax(0,1fr)] gap-6">
          <header>
            <h1 className="font-display text-display font-semibold">{project.name}</h1>
            <p className="selectable mt-1 font-mono text-caption text-muted-foreground">{project.rootPath}</p>
          </header>
          {statusError && (
            <div role="alert" className="hatch flex gap-3 rounded-md border border-caution/50 px-4 py-3 text-caution">
              <TriangleAlert className="mt-0.5 size-4 shrink-0" />
              <span className="text-foreground">{statusError}</span>
            </div>
          )}
          <TaskDashboard projectId={project.id} />
        </div>
      );
    case "new-task":
      return <TaskForm projectId={project.id} />;
    case "task":
      return <TaskDetail key={view.taskId} taskId={view.taskId} tab={view.tab} projectRoot={project.rootPath} />;
    case "edit-task":
      return <EditTask key={view.taskId} taskId={view.taskId} />;
    case "profiles":
      return <ProfilesView projectId={project.id} />;
  }
}

function Toolbar({ projectName, view }: { projectName: string; view: View }) {
  const back = useNavigation((s) => s.back);
  const show = useNavigation((s) => s.show);
  const canGoBack = useNavigation((s) => s.history.length > 0 || s.view.kind !== "dashboard");

  return (
    <div className="flex h-12 shrink-0 items-center gap-2 border-b px-3">
      <Button
        variant="ghost"
        size="icon-sm"
        onClick={back}
        disabled={!canGoBack}
        aria-label="Back"
        title="Back (Alt+Left)"
      >
        <ArrowLeft />
      </Button>
      <nav aria-label="Breadcrumb" className="min-w-0 flex-1">
        <ol className="flex min-w-0 items-center gap-1 text-muted-foreground">
          <Crumb onClick={view.kind === "dashboard" ? undefined : () => show({ kind: "dashboard" })}>
            {projectName}
          </Crumb>
          {view.kind === "new-task" && <Crumb>New task</Crumb>}
          {(view.kind === "task" || view.kind === "edit-task") && (
            <TaskCrumb
              taskId={view.taskId}
              onClick={view.kind === "edit-task" ? () => show({ kind: "task", taskId: view.taskId }) : undefined}
            />
          )}
          {view.kind === "edit-task" && <Crumb>Edit</Crumb>}
          {view.kind === "profiles" && <Crumb>Verification profiles</Crumb>}
        </ol>
      </nav>
      {view.kind === "dashboard" && (
        <Button variant="ghost" size="sm" onClick={() => show({ kind: "profiles" })}>
          <ListChecks />
          Verification profiles
        </Button>
      )}
      {view.kind === "dashboard" && (
        <Button variant="outline" size="sm" onClick={() => show({ kind: "new-task" })} title="New task (Ctrl+N)">
          <Plus />
          New task
          <kbd className="ml-1 font-sans text-caption opacity-70">Ctrl+N</kbd>
        </Button>
      )}
    </div>
  );
}

function TaskCrumb({ taskId, onClick }: { taskId: string; onClick?: () => void }) {
  const task = useTask(taskId);
  return <Crumb onClick={onClick}>{task.data?.title ?? "Task"}</Crumb>;
}

function Crumb({ children, onClick }: { children: React.ReactNode; onClick?: () => void }) {
  return (
    <li className="flex min-w-0 items-center gap-1 first:[&>svg]:hidden">
      <ChevronRight className="size-3.5 shrink-0 opacity-60" aria-hidden />
      {onClick ? (
        <button type="button" onClick={onClick} className="truncate rounded px-1 hover:bg-accent hover:text-foreground">
          {children}
        </button>
      ) : (
        <span aria-current="page" className="truncate px-1 text-foreground">
          {children}
        </span>
      )}
    </li>
  );
}

function StatusBar({ details }: { details: ProjectDetailsDto | null }) {
  const status = details?.status ?? null;
  return (
    <footer
      aria-label="Repository status"
      className="col-start-2 flex h-6 items-center gap-4 border-t bg-chrome px-3 text-caption text-muted-foreground"
    >
      {details?.statusError ? (
        <span className="flex items-center gap-1.5 text-caution">
          <TriangleAlert className="size-3" />
          Repository unavailable
        </span>
      ) : status ? (
        <>
          <span className="flex items-center gap-1.5" title="Current branch">
            <GitBranch className="size-3" />
            {status.currentBranch ?? "detached HEAD"}
          </span>
          <span className="font-mono" title={status.headCommit ?? undefined}>
            {status.headCommit ? shortCommit(status.headCommit) : "no commits yet"}
          </span>
          <span className={status.isDirty ? "text-caution" : "text-proven"}>
            {status.isDirty ? "Uncommitted changes" : "Clean"}
          </span>
        </>
      ) : null}
      {details?.project.defaultBranch && (
        <span className="ml-auto">Default branch {details.project.defaultBranch}</span>
      )}
    </footer>
  );
}
