import { useEffect, useState } from "react";
import {
  Camera,
  ChevronDown,
  FolderGit2,
  Link2,
  Radar,
  RefreshCw,
  Trash2,
  TriangleAlert,
} from "lucide-react";
import { toast } from "sonner";
import { cn } from "@/lib/utils";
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
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Skeleton } from "@/components/ui/skeleton";
import {
  errorMessage,
  toIpcError,
  type SessionDto,
  type StopSessionRequest,
  type TaskDto,
  type WorktreeDto,
} from "../../lib/ipc";
import {
  AGENT_LABEL,
  formatClock,
  formatDuration,
  formatTime,
  plural,
} from "../../lib/format";
import { AttributionBadge, SessionStatusBadge } from "../tasks/badges";
import {
  useCandidates,
  useCapture,
  useChangeSets,
  useCreateWorktree,
  useLiveTask,
  useRemoveWorktree,
  useSessions,
  useStartSession,
  useStopSession,
  useTaskWorktree,
} from "./api";
import { ChangeSetView } from "./DiffViewer";
import { LinkSessionDialog } from "./LinkSessionDialog";

/**
 * Live execution: the task's worktree, the agent sessions linked to it, and
 * what each session changed. Detection and the file watcher only help; the
 * change sets (captured from Git) are what counts.
 */
export function AgentWork({ task, projectRoot }: { task: TaskDto; projectRoot: string }) {
  const sessions = useSessions(task.id);
  const { worktree, ...worktrees } = useTaskWorktree(task.projectId, task.id);
  const live = useLiveTask(task.id);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [scanning, setScanning] = useState(false);
  const [linking, setLinking] = useState(false);
  const editable = task.status === "active";

  const list = sessions.data ?? [];
  const selected = list.find((s) => s.id === selectedId) ?? list[0] ?? null;

  if (task.status === "draft") {
    return (
      <div className="hatch rounded-md border border-dashed px-6 py-10 text-center text-muted-foreground">
        <p className="text-subhead text-foreground">Start the task before an agent works on it</p>
        <p className="mx-auto mt-1 max-w-md">
          Starting records the baseline commit that every change set is measured against. Then you can
          link agent sessions here.
        </p>
      </div>
    );
  }

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-6">
      <WorktreeStrip
        task={task}
        worktree={worktree}
        loading={worktrees.isPending}
        error={worktrees.isError ? errorMessage(worktrees.error) : null}
        editable={editable}
      />

      <section aria-labelledby="sessions-heading" className="grid gap-3">
        <div className="flex items-center gap-2">
          <h3 id="sessions-heading" className="text-subhead font-semibold">
            Sessions
          </h3>
          <span className="text-muted-foreground tabular">{list.length || ""}</span>
          {editable && (
            <div className="ml-auto flex gap-2">
              <Button variant="outline" size="sm" onClick={() => setScanning((v) => !v)} aria-expanded={scanning}>
                <Radar />
                Find running agents
              </Button>
              <Button variant="outline" size="sm" onClick={() => setLinking(true)}>
                <Link2 />
                Link by hand
              </Button>
            </div>
          )}
        </div>

        {scanning && editable && (
          <Candidates taskId={task.id} onLinked={(id) => { setSelectedId(id); setScanning(false); }} />
        )}

        {sessions.isPending ? (
          <Skeleton className="h-24 w-full" />
        ) : sessions.isError ? (
          <p role="alert" className="text-refuted">
            {errorMessage(sessions.error)}
          </p>
        ) : list.length === 0 ? (
          <div className="rounded-md border border-dashed px-6 py-8 text-center text-muted-foreground">
            <p className="text-foreground">No agent sessions linked yet</p>
            <p className="mx-auto mt-1 max-w-md">
              {editable
                ? "Start your agent in the task's worktree, then use Find running agents. If Verity cannot see it, link it by hand."
                : "This task is closed, so no new sessions can be linked."}
            </p>
          </div>
        ) : (
          <div className="grid grid-cols-[15rem_minmax(0,1fr)] gap-4">
            <SessionList sessions={list} selectedId={selected?.id ?? null} onSelect={setSelectedId} />
            {selected && (
              <SessionDetail
                key={selected.id}
                session={selected}
                editable={editable}
                pending={live.pendingIn(selected.workingDirectory)}
                onCaptured={() => live.clear(selected.workingDirectory)}
              />
            )}
          </div>
        )}
      </section>

      {linking && (
        <LinkSessionDialog
          open={linking}
          onOpenChange={setLinking}
          taskId={task.id}
          projectRoot={projectRoot}
          worktree={worktree}
          onLinked={setSelectedId}
        />
      )}
    </div>
  );
}

/* ------------------------------------------------------------------ */

function WorktreeStrip({
  task,
  worktree,
  loading,
  error,
  editable,
}: {
  task: TaskDto;
  worktree: WorktreeDto | null;
  loading: boolean;
  error: string | null;
  editable: boolean;
}) {
  const create = useCreateWorktree(task.projectId);
  const remove = useRemoveWorktree(task.projectId);
  const [confirm, setConfirm] = useState<null | "remove" | "force">(null);

  const doRemove = (force: boolean) =>
    remove.mutate(
      { taskId: task.id, force },
      {
        onSuccess: (w) => {
          setConfirm(null);
          toast.success("Worktree removed", { description: `Branch ${w.branch} was kept.` });
        },
        onError: (err) => {
          if (toIpcError(err).code === "worktree_dirty") setConfirm("force");
          else {
            setConfirm(null);
            toast.error(errorMessage(err));
          }
        },
      },
    );

  if (loading) return <Skeleton className="h-16 w-full" />;

  return (
    <section
      aria-label="Worktree"
      className={cn(
        "flex items-start gap-3 rounded-md border px-4 py-3",
        worktree && !worktree.missing ? "bg-panel" : "hatch text-caution border-caution/40",
      )}
    >
      <FolderGit2 className={cn("mt-0.5 size-4 shrink-0", worktree && !worktree.missing ? "text-seal" : "")} />
      <div className="min-w-0 flex-1 text-foreground">
        {error ? (
          <p role="alert" className="text-refuted">{error}</p>
        ) : worktree ? (
          <>
            <p className="flex flex-wrap items-center gap-x-3 gap-y-1">
              <span className="font-medium">Task worktree</span>
              <span className="font-mono text-caption text-muted-foreground">{worktree.branch}</span>
              {worktree.missing && <span className="text-caution">The folder is gone. Remove it to clean up.</span>}
            </p>
            <p className="selectable mt-1 truncate font-mono text-caption text-muted-foreground" title={worktree.path}>
              {worktree.path}
            </p>
          </>
        ) : (
          <>
            <p className="font-medium">No worktree for this task</p>
            <p className="mt-0.5 text-muted-foreground">
              {task.baseline?.commit
                ? "Agents working in the project folder get low attribution, because your own edits mix in. A worktree is a separate checkout of the baseline commit. It reduces interference; it is not a sandbox."
                : "A worktree needs a baseline commit, and this repository had no commits when the task started."}
            </p>
          </>
        )}
      </div>
      {editable && !error && (
        worktree ? (
          <Button variant="ghost" size="sm" onClick={() => setConfirm("remove")} disabled={remove.isPending}>
            <Trash2 />
            Remove
          </Button>
        ) : task.baseline?.commit ? (
          <Button
            size="sm"
            disabled={create.isPending}
            onClick={() =>
              create.mutate(task.id, {
                onSuccess: (w) => toast.success("Worktree created", { description: w.path }),
                onError: (err) => toast.error(errorMessage(err)),
              })
            }
          >
            Create worktree
          </Button>
        ) : null
      )}

      <AlertDialog open={confirm !== null} onOpenChange={(o) => !o && setConfirm(null)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              {confirm === "force" ? "The worktree has unsaved changes" : "Remove the task worktree?"}
            </AlertDialogTitle>
            <AlertDialogDescription>
              {confirm === "force"
                ? "It has modified, staged or untracked files that are not committed. Removing it deletes them. Committed work stays on the branch."
                : `The folder is deleted. The branch ${worktree?.branch ?? ""} and its commits are kept.`}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Keep worktree</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              onClick={(e) => {
                e.preventDefault();
                doRemove(confirm === "force");
              }}
              disabled={remove.isPending}
            >
              {confirm === "force" ? "Delete changes and remove" : "Remove worktree"}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </section>
  );
}

/* ------------------------------------------------------------------ */

function Candidates({ taskId, onLinked }: { taskId: string; onLinked: (sessionId: string) => void }) {
  const candidates = useCandidates(taskId, true);
  const start = useStartSession();

  return (
    <div className="rounded-md border bg-panel">
      <div className="flex items-center gap-2 border-b px-4 py-2">
        <span className="font-medium">Running agents in this task's folders</span>
        <Button
          variant="ghost"
          size="icon-sm"
          className="ml-auto"
          aria-label="Scan again"
          title="Scan again"
          onClick={() => void candidates.refetch()}
          disabled={candidates.isFetching}
        >
          <RefreshCw className={cn(candidates.isFetching && "animate-spin")} />
        </Button>
      </div>
      {candidates.isPending ? (
        <p className="px-4 py-3 text-muted-foreground">Looking for Claude Code and OpenCode…</p>
      ) : candidates.isError ? (
        <p role="alert" className="px-4 py-3 text-refuted">{errorMessage(candidates.error)}</p>
      ) : candidates.data.length === 0 ? (
        <p className="px-4 py-3 text-muted-foreground">
          No Claude Code or OpenCode session is running in the task's worktree or the project folder. Start one
          there and scan again, or link it by hand.
        </p>
      ) : (
        <ul className="divide-y">
          {candidates.data.map((c) => (
            <li key={c.pid} className="flex items-center gap-3 px-4 py-2.5">
              <div className="min-w-0 flex-1">
                <p className="flex items-center gap-2">
                  <span className="font-medium">{AGENT_LABEL[c.agentType]}</span>
                  <span className="text-caption text-muted-foreground tabular">process {c.pid}</span>
                  {c.startedAt && (
                    <span className="text-caption text-muted-foreground">started {formatClock(c.startedAt)}</span>
                  )}
                </p>
                <p className="truncate font-mono text-caption text-muted-foreground" title={c.workingDirectory}>
                  {c.workingDirectory}
                </p>
              </div>
              <AttributionBadge attribution={c.attribution} />
              <Button
                size="sm"
                disabled={start.isPending}
                onClick={() =>
                  start.mutate(
                    { taskId, agentType: c.agentType, pid: c.pid },
                    {
                      onSuccess: (s) => {
                        toast.success(`Linked ${AGENT_LABEL[s.agentType]}`);
                        onLinked(s.id);
                      },
                      onError: (err) => toast.error(errorMessage(err)),
                    },
                  )
                }
              >
                Link
              </Button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/* ------------------------------------------------------------------ */

function SessionList({
  sessions,
  selectedId,
  onSelect,
}: {
  sessions: SessionDto[];
  selectedId: string | null;
  onSelect: (id: string) => void;
}) {
  const now = useNow();
  return (
    <ul aria-label="Sessions" className="grid content-start gap-1">
      {sessions.map((s) => {
        const active = s.id === selectedId;
        return (
          <li key={s.id}>
            <button
              type="button"
              aria-current={active ? "true" : undefined}
              onClick={() => onSelect(s.id)}
              className={cn(
                "w-full rounded-md border px-3 py-2 text-left",
                active ? "border-seal/50 bg-seal/10" : "border-transparent hover:bg-accent",
              )}
            >
              <span className="flex items-center justify-between gap-2">
                <span className="truncate font-medium">{AGENT_LABEL[s.agentType]}</span>
                <SessionStatusBadge status={s.status} />
              </span>
              <span className="mt-1 flex items-center justify-between gap-2 text-caption text-muted-foreground">
                <span>
                  {formatClock(s.startedAt)}, {formatDuration(s.startedAt, s.endedAt, now)}
                </span>
                <span className={s.attribution === "low" ? "text-caution" : ""}>
                  {s.attribution === "high" ? "High" : "Low"}
                </span>
              </span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

const STOP_OUTCOMES: { status: NonNullable<StopSessionRequest["status"]>; label: string }[] = [
  { status: "completed", label: "End session" },
  { status: "failed", label: "End as failed" },
  { status: "interrupted", label: "End as interrupted" },
];

function SessionDetail({
  session,
  editable,
  pending,
  onCaptured,
}: {
  session: SessionDto;
  editable: boolean;
  pending: { totalChanged: number; truncated: boolean } | null;
  onCaptured: () => void;
}) {
  const changeSets = useChangeSets(session.id);
  const capture = useCapture();
  const stop = useStopSession();
  const [captureId, setCaptureId] = useState<string | null>(null);
  const running = session.status === "running";
  const sets = changeSets.data ?? [];
  const current = sets.find((c) => c.id === captureId) ?? sets[0] ?? null;

  const doCapture = () =>
    capture.mutate(session.id, {
      onSuccess: (cs) => {
        setCaptureId(cs.id);
        onCaptured();
        toast.success("Changes captured", { description: plural(cs.files.length, "changed file") });
      },
      onError: (err) => toast.error(errorMessage(err)),
    });

  const doStop = (status: NonNullable<StopSessionRequest["status"]>) =>
    stop.mutate(
      { sessionId: session.id, status },
      {
        onSuccess: ({ finalChangeSet, captureError }) => {
          onCaptured();
          if (finalChangeSet) setCaptureId(finalChangeSet.id);
          if (captureError) {
            toast.warning("Session ended, but the final capture failed", { description: captureError });
          } else {
            toast.success("Session ended", {
              description: finalChangeSet ? `Final capture: ${plural(finalChangeSet.files.length, "changed file")}` : undefined,
            });
          }
        },
        onError: (err) => toast.error(errorMessage(err)),
      },
    );

  return (
    <article aria-label={`${AGENT_LABEL[session.agentType]} session`} className="grid min-w-0 content-start gap-4">
      <AttributionBand attribution={session.attribution} />

      <div className="flex flex-wrap items-start gap-x-8 gap-y-2">
        <dl className="grid min-w-0 flex-1 grid-cols-[7rem_minmax(0,1fr)] gap-x-3 gap-y-1">
          <dt className="text-muted-foreground">Folder</dt>
          <dd className="selectable truncate font-mono text-caption leading-5" title={session.workingDirectory}>
            {session.workingDirectory}
          </dd>
          <dt className="text-muted-foreground">Started</dt>
          <dd>
            {formatTime(session.startedAt)}
            {session.endedAt && <span className="text-muted-foreground">, ended {formatClock(session.endedAt)}</span>}
          </dd>
          <dt className="text-muted-foreground">Linked</dt>
          <dd>
            {session.origin === "detected"
              ? `Detected${session.pid !== null ? `, process ${session.pid}` : ""}. Ends on its own when the process exits.`
              : "By hand. End it yourself when the agent is done."}
          </dd>
          {session.externalId && (
            <>
              <dt className="text-muted-foreground">Agent's id</dt>
              <dd className="selectable truncate font-mono text-caption leading-5">{session.externalId}</dd>
            </>
          )}
        </dl>

        {running && editable && (
          <div className="flex shrink-0 items-center gap-2">
            <Button onClick={doCapture} disabled={capture.isPending}>
              <Camera />
              Capture changes
            </Button>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button variant="outline" disabled={stop.isPending}>
                  End session
                  <ChevronDown />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" className="w-48">
                {STOP_OUTCOMES.map((o) => (
                  <DropdownMenuItem
                    key={o.status}
                    variant={o.status === "failed" ? "destructive" : "default"}
                    onSelect={() => doStop(o.status)}
                  >
                    {o.label}
                  </DropdownMenuItem>
                ))}
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        )}
      </div>

      {running && pending && (
        <p className="flex items-center gap-2 rounded-md border border-seal/40 px-3 py-2 text-seal">
          <span>
            The file watcher saw {pending.truncated ? "at least " : ""}
            {plural(pending.totalChanged, "file")} change since the last capture. They are not recorded until you
            capture them.
          </span>
        </p>
      )}

      <section aria-label="Captures" className="grid gap-3">
        {changeSets.isPending ? (
          <Skeleton className="h-40 w-full" />
        ) : changeSets.isError ? (
          <p role="alert" className="text-refuted">{errorMessage(changeSets.error)}</p>
        ) : sets.length === 0 ? (
          <p className="rounded-md border border-dashed px-4 py-6 text-center text-muted-foreground">
            {running
              ? "Nothing captured yet. Capture changes to record what the agent has changed against the baseline."
              : "This session ended without a capture."}
          </p>
        ) : (
          <>
            <CaptureTimeline
              captures={sets.map((c) => ({ id: c.id, at: c.capturedAt, files: c.files.length }))}
              selectedId={current?.id ?? null}
              onSelect={setCaptureId}
            />
            {current && <ChangeSetView key={current.id} changeSet={current} />}
          </>
        )}
      </section>
    </article>
  );
}

/** Captures as a row of stops, oldest on the left, so the order reads as time. */
function CaptureTimeline({
  captures,
  selectedId,
  onSelect,
}: {
  captures: { id: string; at: string; files: number }[];
  selectedId: string | null;
  onSelect: (id: string) => void;
}) {
  const ordered = [...captures].reverse();
  return (
    <div className="flex items-center gap-3">
      <span className="text-muted-foreground">Captures</span>
      <ol aria-label="Captures" className="flex min-w-0 flex-1 items-center overflow-x-auto py-1">
        {ordered.map((c, i) => {
          const active = c.id === selectedId;
          return (
            <li key={c.id} className="flex items-center">
              {i > 0 && <span aria-hidden className="h-px w-5 bg-border" />}
              <button
                type="button"
                aria-pressed={active}
                onClick={() => onSelect(c.id)}
                title={formatTime(c.at)}
                className={cn(
                  "flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-caption tabular",
                  active ? "border-seal bg-seal text-seal-foreground" : "hover:bg-accent",
                )}
              >
                {formatClock(c.at)}
                <span className={active ? "" : "text-muted-foreground"}>{plural(c.files, "file")}</span>
              </button>
            </li>
          );
        })}
      </ol>
    </div>
  );
}

/** Spelled out every time, never collapsed: attribution must not look stronger than it is. */
export function AttributionBand({ attribution }: { attribution: SessionDto["attribution"] }) {
  return attribution === "high" ? (
    <div className="flex items-start gap-3 rounded-md border border-proven/30 bg-proven/8 px-4 py-3">
      <AttributionBadge attribution="high" />
      <p className="text-foreground">
        This session works in the task's own worktree, so changes there belong to this task. That still does not
        prove which tool made them, and a worktree is not a sandbox.
      </p>
    </div>
  ) : (
    <div role="note" className="hatch flex items-start gap-3 rounded-md border border-caution/50 px-4 py-3 text-caution">
      <TriangleAlert className="mt-0.5 size-4 shrink-0" />
      <div className="text-foreground">
        <p className="font-medium text-caution">Low attribution</p>
        <p className="mt-0.5">
          This session works in the project's main folder, where your own edits and other tools mix in. Changes
          captured here may not all come from the agent.
        </p>
      </div>
    </div>
  );
}

/** The current time, refreshed every 30 s, for running durations. */
function useNow(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), 30_000);
    return () => window.clearInterval(id);
  }, []);
  return now;
}
