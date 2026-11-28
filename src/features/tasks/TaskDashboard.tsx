import { useState } from "react";
import { ChevronRight, ListChecks, Plus } from "lucide-react";
import { errorMessage, type TaskDto, type TaskStatus } from "../../lib/ipc";
import { useNavigation } from "../../lib/navigation";
import { TaskStatusBadge } from "./badges";
import { useTasks } from "./api";

/** Sections shown by default, in the order a developer cares about them. */
const OPEN_SECTIONS: { status: TaskStatus; title: string }[] = [
  { status: "active", title: "Active" },
  { status: "draft", title: "Drafts" },
  { status: "completed", title: "Completed" },
];

export function TaskDashboard({ projectId }: { projectId: string }) {
  const show = useNavigation((s) => s.show);
  const tasks = useTasks(projectId);
  const [showArchived, setShowArchived] = useState(false);

  const list = tasks.data ?? [];
  const byStatus = (status: TaskStatus) => list.filter((t) => t.status === status);
  const archived = byStatus("archived");

  return (
    <section aria-labelledby="tasks-heading">
      <div className="flex items-center justify-between">
        <h2 id="tasks-heading" className="text-lg font-semibold tracking-tight">
          Tasks
        </h2>
        <button
          type="button"
          onClick={() => show({ kind: "new-task" })}
          className="flex items-center gap-1.5 rounded-md bg-emerald-500 px-3 py-1.5 text-sm font-medium text-zinc-950 hover:bg-emerald-400"
        >
          <Plus className="size-4" />
          New task
        </button>
      </div>

      {tasks.isPending ? (
        <p className="mt-4 text-zinc-400">Loading…</p>
      ) : tasks.isError ? (
        <p role="alert" className="mt-4 text-red-400">
          {errorMessage(tasks.error)}
        </p>
      ) : list.length === 0 ? (
        <div className="mt-6 flex flex-col items-center gap-2 rounded-md border border-dashed border-zinc-800 py-12 text-center">
          <ListChecks className="size-8 text-zinc-600" />
          <p className="text-sm text-zinc-300">No tasks yet</p>
          <p className="max-w-sm text-xs text-zinc-500">
            Register the work and its acceptance criteria before asking an agent to implement it.
          </p>
        </div>
      ) : (
        <>
          <dl className="mt-4 grid grid-cols-4 gap-3">
            {(["active", "draft", "completed", "archived"] as const).map((status) => (
              <div key={status} className="rounded-md border border-zinc-800 px-3 py-2">
                <dt className="text-xs capitalize text-zinc-500">{status}</dt>
                <dd className="text-xl font-semibold">{byStatus(status).length}</dd>
              </div>
            ))}
          </dl>

          {OPEN_SECTIONS.map(({ status, title }) => {
            const items = byStatus(status);
            return items.length === 0 ? null : (
              <TaskGroup key={status} title={title} tasks={items} />
            );
          })}

          {archived.length > 0 && (
            <div className="mt-6">
              <button
                type="button"
                onClick={() => setShowArchived((v) => !v)}
                aria-expanded={showArchived}
                className="text-sm text-zinc-500 hover:text-zinc-300"
              >
                {showArchived ? "Hide" : "Show"} archived ({archived.length})
              </button>
              {showArchived && <TaskGroup tasks={archived} />}
            </div>
          )}
        </>
      )}
    </section>
  );
}

function TaskGroup({ title, tasks }: { title?: string; tasks: TaskDto[] }) {
  const show = useNavigation((s) => s.show);
  return (
    <div className="mt-6">
      {title && <h3 className="mb-2 text-sm font-medium text-zinc-400">{title}</h3>}
      <ul className="divide-y divide-zinc-800 rounded-md border border-zinc-800">
        {tasks.map((task) => {
          const passed = task.criteria.filter((c) => c.status === "passed").length;
          return (
            <li key={task.id}>
              <button
                type="button"
                onClick={() => show({ kind: "task", taskId: task.id })}
                className="flex w-full items-center gap-3 px-4 py-3 text-left hover:bg-zinc-900"
              >
                <div className="min-w-0 flex-1">
                  <p className="truncate text-sm font-medium">{task.title}</p>
                  <p className="mt-0.5 text-xs text-zinc-500">
                    {task.criteria.length === 0
                      ? "No criteria yet"
                      : `${passed} of ${task.criteria.length} criteria passed`}
                    {" · updated "}
                    {new Date(task.updatedAt).toLocaleDateString()}
                  </p>
                </div>
                <TaskStatusBadge status={task.status} />
                <ChevronRight className="size-4 shrink-0 text-zinc-600" />
              </button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
