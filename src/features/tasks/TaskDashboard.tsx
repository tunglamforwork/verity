import { useState } from "react";
import { ChevronRight, ListChecks } from "lucide-react";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { errorMessage, type CriterionStatus, type TaskDto, type TaskStatus } from "../../lib/ipc";
import { formatTime } from "../../lib/format";
import { useNavigation } from "../../lib/navigation";
import { TaskStatusBadge } from "./badges";
import { useTasks } from "./api";

type Filter = "open" | TaskStatus;

const FILTERS: { value: Filter; label: string }[] = [
  { value: "open", label: "Open" },
  { value: "active", label: "Active" },
  { value: "draft", label: "Drafts" },
  { value: "completed", label: "Completed" },
  { value: "archived", label: "Archived" },
];

/** Open tasks first, in the order a developer cares about them. */
const ORDER: Record<TaskStatus, number> = { active: 0, draft: 1, completed: 2, archived: 3 };

const matches = (filter: Filter, t: TaskDto) =>
  filter === "open" ? t.status !== "archived" : t.status === filter;

export function TaskDashboard({ projectId }: { projectId: string }) {
  const show = useNavigation((s) => s.show);
  const tasks = useTasks(projectId);
  const [filter, setFilter] = useState<Filter>("open");

  const list = tasks.data ?? [];
  const visible = list
    .filter((t) => matches(filter, t))
    .sort((a, b) => ORDER[a.status] - ORDER[b.status] || b.updatedAt.localeCompare(a.updatedAt));

  return (
    <section aria-labelledby="tasks-heading" className="grid gap-3">
      <div className="flex items-center gap-4">
        <h2 id="tasks-heading" className="text-subhead font-semibold">
          Tasks
        </h2>
        {list.length > 0 && (
          <div role="group" aria-label="Show tasks" className="flex rounded-md border p-0.5">
            {FILTERS.map((f) => {
              const count = list.filter((t) => matches(f.value, t)).length;
              const active = filter === f.value;
              return (
                <button
                  key={f.value}
                  type="button"
                  aria-pressed={active}
                  onClick={() => setFilter(f.value)}
                  className={cn(
                    "flex items-center gap-1.5 rounded-[3px] px-2.5 py-0.5",
                    active ? "bg-accent text-foreground" : "text-muted-foreground hover:text-foreground",
                  )}
                >
                  {f.label}
                  <span className="tabular text-caption text-muted-foreground">{count}</span>
                </button>
              );
            })}
          </div>
        )}
      </div>

      {tasks.isPending ? (
        <div className="grid gap-2">
          <Skeleton className="h-12" />
          <Skeleton className="h-12" />
        </div>
      ) : tasks.isError ? (
        <p role="alert" className="text-refuted">
          {errorMessage(tasks.error)}
        </p>
      ) : list.length === 0 ? (
        <div className="flex flex-col items-center gap-2 rounded-md border border-dashed py-12 text-center">
          <ListChecks className="size-7 text-muted-foreground" />
          <p className="text-subhead">No tasks yet</p>
          <p className="max-w-sm text-muted-foreground">
            Write down the work and how you will know it is done before you ask an agent to do it.
          </p>
          <Button className="mt-3" onClick={() => show({ kind: "new-task" })}>
            Create the first task
          </Button>
        </div>
      ) : visible.length === 0 ? (
        <p className="rounded-md border border-dashed px-4 py-6 text-center text-muted-foreground">
          No tasks in this view.
        </p>
      ) : (
        <ul className="divide-y rounded-md border bg-panel">
          {visible.map((task) => (
            <li key={task.id}>
              <button
                type="button"
                onClick={() => show({ kind: "task", taskId: task.id })}
                className="flex w-full items-center gap-4 px-4 py-2.5 text-left hover:bg-accent/60"
              >
                <div className="min-w-0 flex-1">
                  <p className={cn("truncate font-medium", task.status === "archived" && "text-muted-foreground")}>
                    {task.title}
                  </p>
                  <p className="mt-0.5 text-caption text-muted-foreground">Updated {formatTime(task.updatedAt)}</p>
                </div>
                <CriteriaStrip statuses={task.criteria.map((c) => c.status)} />
                <span className="w-20 text-right">
                  <TaskStatusBadge status={task.status} />
                </span>
                <ChevronRight className="size-4 shrink-0 text-muted-foreground" />
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

const SEGMENT: Record<CriterionStatus, string> = {
  passed: "bg-proven",
  failed: "bg-refuted",
  unverified: "hatch-strong border border-muted-foreground/40 text-muted-foreground",
  inconclusive: "hatch-strong border border-caution/60 text-caution",
};

/** One segment per criterion: solid for a result, hatched for "not established". */
function CriteriaStrip({ statuses }: { statuses: CriterionStatus[] }) {
  if (statuses.length === 0) {
    return <span className="w-40 text-right text-caption text-muted-foreground">No criteria</span>;
  }
  const passed = statuses.filter((s) => s === "passed").length;
  const failed = statuses.filter((s) => s === "failed").length;
  const label = `${passed} of ${statuses.length} criteria passed${failed ? `, ${failed} failed` : ""}`;
  return (
    <span className="flex w-40 items-center justify-end gap-2" title={label}>
      <span className="sr-only">{label}</span>
      <span aria-hidden className="flex gap-0.5">
        {statuses.slice(0, 12).map((s, i) => (
          <span key={i} className={cn("h-3 w-1.5 rounded-[1px]", SEGMENT[s])} />
        ))}
      </span>
      <span aria-hidden className="tabular text-caption text-muted-foreground">
        {passed}/{statuses.length}
      </span>
    </span>
  );
}
