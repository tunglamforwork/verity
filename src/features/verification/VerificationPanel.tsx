import { useEffect, useRef, useState } from "react";
import { CircleStop, FolderGit2, Play, Settings2, ShieldAlert, TriangleAlert } from "lucide-react";
import { toast } from "sonner";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import {
  errorMessage,
  toIpcError,
  type CheckDto,
  type IsolationMode,
  type ProfileDto,
  type RunDto,
  type TaskDto,
} from "../../lib/ipc";
import { formatClock, formatDuration, formatTime, plural } from "../../lib/format";
import { useNavigation } from "../../lib/navigation";
import { useTaskWorktree } from "../sessions/api";
import { ApprovalDialog, formatSeconds } from "./ApprovalDialog";
import { CriteriaSection } from "./CriteriaSection";
import { CheckStatusBadge, KIND_LABEL, RunStatusBadge } from "./badges";
import {
  isActive,
  useCancelVerification,
  useLiveRuns,
  useProfiles,
  useRun,
  useRuns,
  useStartVerification,
  type LiveLog,
} from "./api";

const BUILTIN_ONLY = "__builtin__";

/**
 * The task's Verification tab: run a profile's checks against the task's
 * worktree or the project checkout, and watch them live. Everything shown
 * is read back from what was saved, so leaving and returning (or reloading
 * the window) reconnects to a run in progress.
 */
export function VerificationPanel({ task }: { task: TaskDto }) {
  const runs = useRuns(task.id);
  const live = useLiveRuns(task.id);
  const [selectedId, setSelectedId] = useState<string | null>(null);

  const list = runs.data ?? [];
  const selected = list.find((r) => r.id === selectedId) ?? list[0] ?? null;
  const canRun = task.status === "active" || task.status === "completed";

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-6">
      {canRun ? (
        <StartBar task={task} busy={list.some(isActive)} onStarted={setSelectedId} />
      ) : (
        <div className="hatch rounded-md border border-dashed px-6 py-8 text-center text-muted-foreground">
          {task.status === "draft"
            ? "Start the task first: verification compares against the baseline recorded when it starts."
            : "This task is archived. Its past runs are shown below."}
        </div>
      )}

      <CriteriaSection task={task} run={selected} />

      <section aria-labelledby="runs-heading" className="grid gap-3">
        <h3 id="runs-heading" className="text-subhead font-semibold">
          Runs <span className="font-normal text-muted-foreground tabular">{list.length || ""}</span>
        </h3>
        {runs.isPending ? (
          <Skeleton className="h-24 w-full" />
        ) : runs.isError ? (
          <p role="alert" className="text-refuted">{errorMessage(runs.error)}</p>
        ) : list.length === 0 ? (
          <p className="rounded-md border border-dashed px-4 py-6 text-center text-muted-foreground">
            No verification runs yet.
          </p>
        ) : (
          <div className="grid grid-cols-[15rem_minmax(0,1fr)] gap-4">
            <RunList runs={list} selectedId={selected?.id ?? null} onSelect={setSelectedId} />
            {selected && (
              <RunDetail
                key={selected.id}
                runId={selected.id}
                logs={live.logs}
                step={live.progress[selected.id]?.step ?? null}
              />
            )}
          </div>
        )}
      </section>
    </div>
  );
}

/* ------------------------------------------------------------------ */

function StartBar({
  task,
  busy,
  onStarted,
}: {
  task: TaskDto;
  busy: boolean;
  onStarted: (runId: string) => void;
}) {
  const show = useNavigation((s) => s.show);
  const profiles = useProfiles(task.projectId);
  const { worktree } = useTaskWorktree(task.projectId, task.id);
  const start = useStartVerification();
  const usableWorktree = worktree && !worktree.missing ? worktree : null;

  const [profileChoice, setProfileChoice] = useState<string | null>(null);
  const [modeChoice, setModeChoice] = useState<IsolationMode | null>(null);
  const [approving, setApproving] = useState(false);

  const list = profiles.data ?? [];
  const profileValue = profileChoice ?? list[0]?.id ?? BUILTIN_ONLY;
  const profile: ProfileDto | null = list.find((p) => p.id === profileValue) ?? null;
  const mode: IsolationMode = modeChoice ?? (usableWorktree ? "worktree" : "current_directory");
  const needsApproval = profile !== null && profile.commands.some((c) => !c.approved);

  const run = () =>
    start.mutate(
      { taskId: task.id, profileId: profile?.id, isolationMode: mode },
      {
        onSuccess: (res) => onStarted(res.verificationRunId),
        onError: (err) => {
          // Approval can lapse between showing the profile and starting it.
          if (toIpcError(err).code === "approval_required") setApproving(true);
          else toast.error(errorMessage(err));
        },
      },
    );

  return (
    <section aria-label="Run checks" className="grid gap-4 rounded-md border bg-panel p-4">
      <div className="flex flex-wrap items-end gap-3">
        <div className="grid gap-1.5">
          <Label htmlFor="run-profile">Profile</Label>
          <Select value={profileValue} onValueChange={setProfileChoice}>
            <SelectTrigger id="run-profile" className="w-72" aria-label="Profile">
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" align="start">
              {list.map((p) => (
                <SelectItem key={p.id} value={p.id}>
                  {p.name}
                </SelectItem>
              ))}
              <SelectItem value={BUILTIN_ONLY}>Built-in Git checks only</SelectItem>
            </SelectContent>
          </Select>
        </div>
        <Button variant="ghost" onClick={() => show({ kind: "profiles" })}>
          <Settings2 />
          Edit profiles
        </Button>
        <div className="ml-auto flex items-center gap-2">
          {busy && <span className="text-caption text-muted-foreground">A run is in progress.</span>}
          <Button
            disabled={start.isPending || busy}
            onClick={() => (needsApproval ? setApproving(true) : run())}
          >
            {needsApproval ? <ShieldAlert /> : <Play />}
            {needsApproval ? "Review and run" : "Run checks"}
          </Button>
        </div>
      </div>

      {profile && (
        <p className="text-caption text-muted-foreground">
          Git diff and changed files, then {plural(profile.commands.length, "command")}:{" "}
          {profile.commands.map((c) => c.name).join(", ") || "none"}.
          {needsApproval && (
            <span className="text-caution">
              {" "}
              {plural(profile.commands.filter((c) => !c.approved).length, "command")} need your approval first.
            </span>
          )}
        </p>
      )}

      <fieldset className="grid gap-2">
        <legend className="mb-2 font-medium">Where checks run</legend>
        <RadioGroup
          value={mode}
          onValueChange={(v) => setModeChoice(v as IsolationMode)}
          className="grid grid-cols-2 gap-3"
          aria-label="Where checks run"
        >
          <ModeChoice
            value="worktree"
            title="Task worktree"
            disabled={!usableWorktree}
            detail={
              usableWorktree
                ? `${usableWorktree.path}. A separate checkout, so checks do not touch your files. It is not a sandbox: checks can still reach the rest of this computer.`
                : "This task has no worktree. Create one on the Agent work tab."
            }
          />
          <ModeChoice
            value="current_directory"
            title="Project folder"
            caution
            detail="Your own checkout. Checks here can interfere with work in progress: build output, lock files, a running dev server."
          />
        </RadioGroup>
      </fieldset>

      {start.isError && toIpcError(start.error).code !== "approval_required" && (
        <p role="alert" className="text-refuted">
          {errorMessage(start.error)}
        </p>
      )}

      {profile && (
        <ApprovalDialog
          profile={profile}
          open={approving}
          onOpenChange={setApproving}
          onApproved={run}
        />
      )}
    </section>
  );
}

function ModeChoice({
  value,
  title,
  detail,
  disabled,
  caution,
}: {
  value: IsolationMode;
  title: string;
  detail: string;
  disabled?: boolean;
  caution?: boolean;
}) {
  return (
    <Label
      className={cn(
        "flex items-start gap-3 rounded-md border p-3 font-normal has-data-checked:border-seal/60",
        caution && "hatch border-caution/40",
        disabled && "opacity-50",
      )}
    >
      <RadioGroupItem value={value} disabled={disabled} className="mt-0.5" aria-label={title} />
      <span className="grid min-w-0 gap-1">
        <span className="flex items-center gap-2 font-medium">
          {caution ? <TriangleAlert className="size-3.5 text-caution" /> : <FolderGit2 className="size-3.5 text-seal" />}
          {title}
        </span>
        <span className={cn("text-caption", caution ? "text-caution" : "text-muted-foreground")}>{detail}</span>
      </span>
    </Label>
  );
}

/* ------------------------------------------------------------------ */

function counts(run: RunDto) {
  const by = (s: CheckDto["status"]) => run.checks.filter((c) => c.status === s).length;
  return {
    passed: by("passed"),
    failed: by("failed") + by("timed_out"),
    finished: run.checks.filter((c) => !["queued", "running"].includes(c.status)).length,
  };
}

function RunList({
  runs,
  selectedId,
  onSelect,
}: {
  runs: RunDto[];
  selectedId: string | null;
  onSelect: (id: string) => void;
}) {
  return (
    <ul aria-label="Verification runs" className="grid content-start gap-1">
      {runs.map((r) => {
        const c = counts(r);
        const active = r.id === selectedId;
        return (
          <li key={r.id}>
            <button
              type="button"
              aria-current={active ? "true" : undefined}
              onClick={() => onSelect(r.id)}
              className={cn(
                "w-full rounded-md border px-3 py-2 text-left",
                active ? "border-seal/50 bg-seal/10" : "border-transparent hover:bg-accent",
              )}
            >
              <span className="flex items-center justify-between gap-2">
                <span className="truncate font-medium">{r.profileName}</span>
                <RunStatusBadge status={r.status} />
              </span>
              <span className="mt-1 flex items-center justify-between gap-2 text-caption text-muted-foreground">
                <span>{formatClock(r.createdAt)}</span>
                <span className="tabular">
                  <span className="text-proven">{c.passed} passed</span>
                  {c.failed > 0 && <span className="text-refuted">, {c.failed} failed</span>}
                </span>
              </span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

function RunDetail({
  runId,
  logs,
  step,
}: {
  runId: string;
  logs: Record<string, LiveLog>;
  step: string | null;
}) {
  const query = useRun(runId);
  const cancel = useCancelVerification();
  const [checkId, setCheckId] = useState<string | null>(null);

  if (query.isPending) return <Skeleton className="h-64 w-full" />;
  if (query.isError) return <p role="alert" className="text-refuted">{errorMessage(query.error)}</p>;

  const run = query.data;
  const c = counts(run);
  const total = run.checks.length;
  const running = run.checks.find((x) => x.status === "running") ?? null;
  const check =
    run.checks.find((x) => x.id === checkId) ??
    running ??
    [...run.checks].reverse().find((x) => x.status !== "queued") ??
    run.checks[0] ??
    null;

  return (
    <article aria-label="Verification run" className="grid min-w-0 content-start gap-4">
      <header className="flex flex-wrap items-start gap-x-8 gap-y-2">
        <dl className="grid min-w-0 flex-1 grid-cols-[7rem_minmax(0,1fr)] gap-x-3 gap-y-1">
          <dt className="text-muted-foreground">Status</dt>
          <dd className="flex items-center gap-2">
            <RunStatusBadge status={run.status} />
            <span className="text-caption text-muted-foreground tabular">
              {c.finished} of {total} checks finished
              {isActive(run) && running && `: running ${running.name}`}
              {isActive(run) && !running && step && `: ${step}`}
            </span>
          </dd>
          <dt className="text-muted-foreground">Checkout</dt>
          <dd className="selectable truncate font-mono text-caption leading-5" title={run.workingDirectory}>
            {run.isolationMode === "worktree" ? "Task worktree" : "Project folder"}: {run.workingDirectory}
          </dd>
          <dt className="text-muted-foreground">Started</dt>
          <dd>
            {formatTime(run.startedAt ?? run.createdAt)}
            {run.finishedAt && (
              <span className="text-muted-foreground">
                , took {formatDuration(run.startedAt ?? run.createdAt, run.finishedAt)}
              </span>
            )}
          </dd>
        </dl>
        {isActive(run) && (
          <Button
            variant="outline"
            disabled={cancel.isPending}
            onClick={() =>
              cancel.mutate(run.id, {
                onSuccess: () => toast.info("Cancelling: ending the running check's processes"),
                onError: (err) => toast.error(errorMessage(err)),
              })
            }
          >
            <CircleStop />
            Cancel run
          </Button>
        )}
      </header>

      <div
        role="progressbar"
        aria-label="Checks finished"
        aria-valuemin={0}
        aria-valuemax={total}
        aria-valuenow={c.finished}
        className="flex h-1.5 gap-0.5"
      >
        {run.checks.map((x) => (
          <span
            key={x.id}
            className={cn(
              "flex-1 rounded-[1px]",
              x.status === "passed" && "bg-proven",
              (x.status === "failed" || x.status === "timed_out") && "bg-refuted",
              x.status === "running" && "animate-pulse bg-seal",
              (x.status === "queued" || x.status === "skipped" || x.status === "cancelled") &&
                "hatch-strong border border-muted-foreground/40 text-muted-foreground",
            )}
          />
        ))}
      </div>

      {run.error && (
        <p className={cn("rounded-md border px-3 py-2", run.status === "failed" ? "border-refuted/40 text-refuted" : "hatch border-caution/40 text-caution")}>
          {run.error}
        </p>
      )}
      {run.status === "completed" && (
        <p className="text-caption text-muted-foreground">
          These are check results, not a verdict: a passing check counts for a criterion only when it is mapped to
          it. See Acceptance criteria above.
        </p>
      )}

      <div className="grid grid-cols-[16rem_minmax(0,1fr)] gap-4">
        <ol aria-label="Checks" className="grid content-start gap-px rounded-md border bg-panel">
          {run.checks.map((x) => (
            <li key={x.id}>
              <button
                type="button"
                aria-current={x.id === check?.id ? "true" : undefined}
                onClick={() => setCheckId(x.id)}
                className={cn(
                  "flex w-full items-center gap-2 px-3 py-2 text-left",
                  x.id === check?.id ? "bg-seal/10" : "hover:bg-accent",
                )}
              >
                <span className="min-w-0 flex-1">
                  <span className="block truncate font-medium">{x.name}</span>
                  <span className="block text-caption text-muted-foreground">{KIND_LABEL[x.kind]}</span>
                </span>
                <CheckStatusBadge status={x.status} />
              </button>
            </li>
          ))}
        </ol>
        {check && <CheckPane check={check} live={logs[check.id] ?? null} />}
      </div>
    </article>
  );
}

function CheckPane({ check, live }: { check: CheckDto; live: LiveLog | null }) {
  const scroller = useRef<HTMLDivElement>(null);
  const [follow, setFollow] = useState(true);
  const running = check.status === "running";
  const saved = check.output;
  const liveText = live?.chunks.length ?? 0;

  useEffect(() => {
    const el = scroller.current;
    if (el && follow) el.scrollTop = el.scrollHeight;
  }, [liveText, live?.bytes, follow, saved]);

  return (
    <section aria-label={`Check ${check.name}`} className="grid min-w-0 content-start gap-3">
      <div className="grid gap-1">
        <p className="flex items-center gap-2">
          <span className="font-medium">{check.name}</span>
          <CheckStatusBadge status={check.status} />
          {check.exitCode !== null && (
            <span className="text-caption text-muted-foreground tabular">exit code {check.exitCode}</span>
          )}
        </p>
        {check.message && <p className={cn(check.status === "passed" ? "text-muted-foreground" : "text-foreground")}>{check.message}</p>}
        {check.command ? (
          <p className="selectable flex flex-wrap items-center gap-1 font-mono text-caption">
            <span className="font-medium">{check.command.program}</span>
            {check.command.args.map((a, i) => (
              <span key={i} className="rounded-[3px] border px-1 whitespace-pre">
                {a}
              </span>
            ))}
            <span className="text-muted-foreground">
              in {check.command.workingDir}, limit {formatSeconds(check.command.timeoutSecs)}
            </span>
          </p>
        ) : (
          <p className="text-caption text-muted-foreground">Built in: Verity reads the checkout with Git.</p>
        )}
      </div>

      <div
        ref={scroller}
        onScroll={(e) => {
          const el = e.currentTarget;
          setFollow(el.scrollHeight - el.scrollTop - el.clientHeight < 24);
        }}
        aria-label="Output"
        role="log"
        aria-live={running ? "polite" : "off"}
        className="selectable max-h-[28rem] min-h-40 overflow-auto rounded-md border bg-background p-3 font-mono text-caption leading-5"
      >
        {running || !saved ? (
          live && live.chunks.length > 0 ? (
            live.chunks.map((c, i) => (
              <span key={i} className={cn("whitespace-pre-wrap", c.stream === "stderr" && "text-caution")}>
                {c.text}
              </span>
            ))
          ) : (
            <span className="text-muted-foreground">
              {running
                ? "Waiting for output… (output from before this window opened appears when the check finishes)"
                : check.status === "queued"
                  ? "Not started yet."
                  : "No output."}
            </span>
          )
        ) : (
          <SavedOutput output={saved} />
        )}
      </div>
    </section>
  );
}

function SavedOutput({ output }: { output: NonNullable<CheckDto["output"]> }) {
  if (!output.stdout && !output.stderr) return <span className="text-muted-foreground">No output.</span>;
  return (
    <>
      {output.truncated && (
        <p className="mb-2 font-sans text-caution">
          Long output: Verity kept the start and the end of each stream ({plural(output.stdoutBytes, "byte")} on
          stdout, {plural(output.stderrBytes, "byte")} on stderr in total).
        </p>
      )}
      {output.stdout && <span className="whitespace-pre-wrap">{output.stdout}</span>}
      {output.stderr && (
        <>
          <p className="mt-3 mb-1 font-sans text-caption text-muted-foreground">stderr</p>
          <span className="whitespace-pre-wrap text-caution">{output.stderr}</span>
        </>
      )}
    </>
  );
}
