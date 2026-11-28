import { useState } from "react";
import { ArrowLeft, CheckCircle2, Pencil, Play } from "lucide-react";
import { errorMessage, type TaskDto } from "../../lib/ipc";
import { useNavigation } from "../../lib/navigation";
import { CriterionStatusBadge, METHOD_LABEL, TaskStatusBadge } from "./badges";
import { useArchiveTask, useCompleteTask, useStartTask, useTask } from "./api";

export function TaskDetail({ taskId }: { taskId: string }) {
  const show = useNavigation((s) => s.show);
  const query = useTask(taskId);

  return (
    <div className="max-w-3xl">
      <button
        type="button"
        onClick={() => show({ kind: "dashboard" })}
        className="mb-4 flex items-center gap-1 text-sm text-zinc-400 hover:text-zinc-200"
      >
        <ArrowLeft className="size-4" />
        Back to tasks
      </button>
      {query.isPending ? (
        <p className="text-zinc-400">Loading…</p>
      ) : query.isError ? (
        <p role="alert" className="text-red-400">
          {errorMessage(query.error)}
        </p>
      ) : (
        <TaskView task={query.data} />
      )}
    </div>
  );
}

function TaskView({ task }: { task: TaskDto }) {
  const show = useNavigation((s) => s.show);
  const start = useStartTask();
  const complete = useCompleteTask();
  const archive = useArchiveTask();
  const [confirmingArchive, setConfirmingArchive] = useState(false);

  const busy = start.isPending || complete.isPending || archive.isPending;
  const error = start.error ?? complete.error ?? archive.error;
  const canEdit = task.status === "draft" || task.status === "active";
  const hasCriteria = task.criteria.length > 0;

  return (
    <>
      <div className="flex items-start justify-between gap-4">
        <h2 className="text-2xl font-semibold tracking-tight">{task.title}</h2>
        <TaskStatusBadge status={task.status} />
      </div>

      <div className="mt-4 flex flex-wrap items-center gap-2">
        {task.status === "draft" && (
          <PrimaryButton
            disabled={busy || !hasCriteria}
            onClick={() => start.mutate(task.id)}
            title={hasCriteria ? undefined : "Add an acceptance criterion first"}
          >
            <Play className="size-4" />
            Start task
          </PrimaryButton>
        )}
        {task.status === "active" && (
          <PrimaryButton disabled={busy} onClick={() => complete.mutate(task.id)}>
            <CheckCircle2 className="size-4" />
            Mark completed
          </PrimaryButton>
        )}
        {canEdit && (
          <button
            type="button"
            onClick={() => show({ kind: "edit-task", taskId: task.id })}
            disabled={busy}
            className="flex items-center gap-1.5 rounded-md border border-zinc-700 px-3 py-1.5 text-sm hover:bg-zinc-900 disabled:opacity-50"
          >
            <Pencil className="size-4" />
            Edit
          </button>
        )}
        {task.status !== "archived" &&
          (confirmingArchive ? (
            <span className="flex items-center gap-2 text-sm">
              <span className="text-zinc-400">Archive permanently?</span>
              <button
                type="button"
                disabled={busy}
                onClick={() => archive.mutate(task.id, { onSettled: () => setConfirmingArchive(false) })}
                className="rounded-md bg-red-500/90 px-3 py-1.5 font-medium text-zinc-950 hover:bg-red-400 disabled:opacity-50"
              >
                Archive
              </button>
              <button
                type="button"
                onClick={() => setConfirmingArchive(false)}
                className="rounded-md px-2 py-1.5 text-zinc-300 hover:bg-zinc-900"
              >
                Keep
              </button>
            </span>
          ) : (
            <button
              type="button"
              onClick={() => setConfirmingArchive(true)}
              disabled={busy}
              className="rounded-md px-3 py-1.5 text-sm text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200 disabled:opacity-50"
            >
              Archive
            </button>
          ))}
      </div>

      {task.status === "draft" && !hasCriteria && (
        <p className="mt-3 text-sm text-amber-300">
          Add at least one acceptance criterion before starting this task.
        </p>
      )}
      {task.status === "active" && (
        <p className="mt-3 text-xs text-zinc-500">
          Marking a task completed records your decision. Criteria stay Unverified until
          independent verification runs.
        </p>
      )}
      {error && (
        <p role="alert" className="mt-3 text-sm text-red-400">
          {errorMessage(error)}
        </p>
      )}

      {task.description && (
        <p className="mt-6 whitespace-pre-wrap text-sm leading-relaxed text-zinc-300">
          {task.description}
        </p>
      )}

      <h3 className="mt-8 text-sm font-medium text-zinc-400">
        Acceptance criteria ({task.criteria.length})
      </h3>
      {hasCriteria ? (
        <ol className="mt-3 divide-y divide-zinc-800 rounded-md border border-zinc-800">
          {task.criteria.map((c, i) => (
            <li key={c.id} className="flex items-start gap-3 px-4 py-3">
              <span className="mt-0.5 w-5 shrink-0 text-right text-sm text-zinc-500">{i + 1}.</span>
              <div className="min-w-0 flex-1">
                <p className="text-sm">{c.description}</p>
                <p className="mt-1 text-xs text-zinc-500">{METHOD_LABEL[c.verificationMethod]}</p>
              </div>
              <CriterionStatusBadge status={c.status} />
            </li>
          ))}
        </ol>
      ) : (
        <p className="mt-3 text-sm text-zinc-500">No criteria defined yet.</p>
      )}

      <dl className="mt-8 grid grid-cols-[8rem_1fr] gap-y-2 text-xs text-zinc-500">
        <dt>Created</dt>
        <dd>{formatTime(task.createdAt)}</dd>
        {task.startedAt && (
          <>
            <dt>Started</dt>
            <dd>{formatTime(task.startedAt)}</dd>
          </>
        )}
        {task.completedAt && (
          <>
            <dt>Completed</dt>
            <dd>{formatTime(task.completedAt)}</dd>
          </>
        )}
        <dt>Last updated</dt>
        <dd>{formatTime(task.updatedAt)}</dd>
      </dl>
    </>
  );
}

function PrimaryButton({
  children,
  ...props
}: React.ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button
      type="button"
      {...props}
      className="flex items-center gap-1.5 rounded-md bg-emerald-500 px-3 py-1.5 text-sm font-medium text-zinc-950 hover:bg-emerald-400 disabled:opacity-50"
    >
      {children}
    </button>
  );
}

function formatTime(iso: string) {
  return new Date(iso).toLocaleString();
}
