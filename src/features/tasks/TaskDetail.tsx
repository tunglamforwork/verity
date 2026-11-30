import { useState } from "react";
import { CheckCircle2, GitCommitHorizontal, Pencil, Play, TriangleAlert } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Skeleton } from "@/components/ui/skeleton";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { errorMessage, type BaselineDto, type TaskDto } from "../../lib/ipc";
import { formatTime, shortCommit } from "../../lib/format";
import { useNavigation, type TaskTab } from "../../lib/navigation";
import { AgentWork } from "../sessions/AgentWork";
import { VerificationPanel } from "../verification/VerificationPanel";
import { CriterionStatusBadge, METHOD_LABEL, TaskStatusBadge } from "./badges";
import { useArchiveTask, useCompleteTask, useStartTask, useTask } from "./api";

export function TaskDetail({
  taskId,
  tab = "overview",
  projectRoot,
}: {
  taskId: string;
  tab?: TaskTab;
  projectRoot: string;
}) {
  const query = useTask(taskId);

  if (query.isPending) {
    return (
      <div className="grid gap-3">
        <Skeleton className="h-8 w-2/3" />
        <Skeleton className="h-4 w-1/3" />
        <Skeleton className="mt-6 h-32 w-full" />
      </div>
    );
  }
  if (query.isError) {
    return (
      <p role="alert" className="text-refuted">
        {errorMessage(query.error)}
      </p>
    );
  }
  return <TaskView task={query.data} tab={tab} projectRoot={projectRoot} />;
}

function TaskView({ task, tab, projectRoot }: { task: TaskDto; tab: TaskTab; projectRoot: string }) {
  const show = useNavigation((s) => s.show);
  const replace = useNavigation((s) => s.replace);
  const start = useStartTask();
  const complete = useCompleteTask();
  const archive = useArchiveTask();
  const [confirmingArchive, setConfirmingArchive] = useState(false);

  const busy = start.isPending || complete.isPending || archive.isPending;
  const error = start.error ?? complete.error ?? archive.error;
  const canEdit = task.status === "draft" || task.status === "active";
  const hasCriteria = task.criteria.length > 0;

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-5">
      <header className="flex items-start gap-4">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-3">
            <h1 className="font-display text-title font-semibold">{task.title}</h1>
            <TaskStatusBadge status={task.status} />
          </div>
          <p className="mt-1 text-caption text-muted-foreground">
            Created {formatTime(task.createdAt)}
            {task.startedAt && `, started ${formatTime(task.startedAt)}`}
            {task.completedAt && `, completed ${formatTime(task.completedAt)}`}
          </p>
        </div>

        <div className="flex shrink-0 items-center gap-2">
          {canEdit && (
            <Button variant="ghost" onClick={() => show({ kind: "edit-task", taskId: task.id })} disabled={busy}>
              <Pencil />
              Edit
            </Button>
          )}
          {task.status !== "archived" && (
            <Button variant="ghost" onClick={() => setConfirmingArchive(true)} disabled={busy}>
              Archive
            </Button>
          )}
          {task.status === "draft" && (
            <Button
              disabled={busy || !hasCriteria}
              onClick={() => start.mutate(task.id)}
              title={hasCriteria ? undefined : "Add an acceptance criterion first"}
            >
              <Play />
              Start task
            </Button>
          )}
          {task.status === "active" && (
            <Button disabled={busy} onClick={() => complete.mutate(task.id)}>
              <CheckCircle2 />
              Mark completed
            </Button>
          )}
        </div>
      </header>

      {task.status === "draft" && !hasCriteria && (
        <p className="text-caution">Add at least one acceptance criterion before starting this task.</p>
      )}
      {error && (
        <p role="alert" className="text-refuted">
          {errorMessage(error)}
        </p>
      )}

      <Tabs value={tab} onValueChange={(v) => replace({ kind: "task", taskId: task.id, tab: v as TaskTab })}>
        <TabsList variant="line" className="w-full justify-start border-b pb-0">
          <TabsTrigger value="overview" className="flex-none px-3">
            Overview
          </TabsTrigger>
          <TabsTrigger value="work" className="flex-none px-3">
            Agent work
          </TabsTrigger>
          <TabsTrigger value="verification" className="flex-none px-3">
            Verification
          </TabsTrigger>
        </TabsList>

        <TabsContent value="overview" className="grid gap-6 pt-4">
          {task.baseline && <Baseline baseline={task.baseline} />}

          {task.description && (
            <p className="selectable max-w-[72ch] whitespace-pre-wrap leading-relaxed">{task.description}</p>
          )}

          <section aria-labelledby="criteria-heading">
            <h2 id="criteria-heading" className="text-subhead font-semibold">
              Acceptance criteria
              <span className="ml-2 font-normal text-muted-foreground tabular">{task.criteria.length}</span>
            </h2>
            {hasCriteria ? (
              <ol className="mt-3 divide-y rounded-md border bg-panel">
                {task.criteria.map((c, i) => (
                  <li key={c.id} className="flex items-start gap-3 px-4 py-3">
                    <span className="w-5 shrink-0 text-right text-muted-foreground tabular">{i + 1}.</span>
                    <div className="min-w-0 flex-1">
                      <p className="selectable">{c.description}</p>
                      <p className="mt-0.5 text-caption text-muted-foreground">{METHOD_LABEL[c.verificationMethod]}</p>
                    </div>
                    <CriterionStatusBadge status={c.status} />
                  </li>
                ))}
              </ol>
            ) : (
              <p className="mt-3 text-muted-foreground">No criteria defined yet.</p>
            )}
            {task.status === "active" && (
              <p className="mt-3 text-caption text-muted-foreground">
                Marking a task completed records your decision. Criteria stay Unverified until independent
                verification runs.
              </p>
            )}
          </section>
        </TabsContent>

        <TabsContent value="work" className="pt-4">
          <AgentWork task={task} projectRoot={projectRoot} />
        </TabsContent>

        <TabsContent value="verification" className="pt-4">
          <VerificationPanel task={task} />
        </TabsContent>
      </Tabs>

      <AlertDialog open={confirmingArchive} onOpenChange={setConfirmingArchive}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Archive this task?</AlertDialogTitle>
            <AlertDialogDescription>
              An archived task is read-only and cannot be reopened. Its sessions and change sets are kept.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Keep task</AlertDialogCancel>
            <AlertDialogAction variant="destructive" onClick={() => archive.mutate(task.id)}>
              Archive task
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}

/** What the task's changes are measured against. A dirty start is spelled out, never hidden. */
function Baseline({ baseline }: { baseline: BaselineDto }) {
  return (
    <section aria-label="Baseline" className="grid gap-2">
      <p className="flex items-center gap-2">
        <GitCommitHorizontal className="size-4 text-muted-foreground" />
        <span className="text-muted-foreground">Baseline</span>
        {baseline.commit ? (
          <span className="selectable font-mono text-caption" title={baseline.commit}>
            {shortCommit(baseline.commit)}
          </span>
        ) : (
          <span>no commits yet</span>
        )}
        <span className="text-muted-foreground">recorded when the task started</span>
      </p>
      {baseline.wasDirty && (
        <div role="note" className="hatch flex items-start gap-3 rounded-md border border-caution/50 px-4 py-3 text-caution">
          <TriangleAlert className="mt-0.5 size-4 shrink-0" />
          <p className="text-foreground">
            <span className="font-medium text-caution">The working tree had uncommitted changes at the start.</span>{" "}
            Those changes predate the task and will appear in its change sets. Do not attribute them to the agent.
          </p>
        </div>
      )}
    </section>
  );
}
