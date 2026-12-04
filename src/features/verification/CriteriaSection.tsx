import { useState } from "react";
import { ClipboardCheck, Link2 } from "lucide-react";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import { Skeleton } from "@/components/ui/skeleton";
import { Textarea } from "@/components/ui/textarea";
import {
  errorMessage,
  type CheckSupportDto,
  type CheckTargetDto,
  type CriterionDto,
  type CriterionEvaluationDto,
  type ProfileDto,
  type ReviewOutcome,
  type RunDto,
  type TaskDto,
} from "../../lib/ipc";
import { formatTime } from "../../lib/format";
import { CriterionStatusBadge, METHOD_LABEL } from "../tasks/badges";
import { CheckStatusBadge, KIND_LABEL, VerdictBadge } from "./badges";
import {
  isActive,
  useCriterionChecks,
  useEvaluation,
  useProfiles,
  useReviewCriterion,
  useSetCriterionChecks,
} from "./api";

const BUILTINS: { kind: "git_diff" | "changed_files"; detail: string }[] = [
  { kind: "git_diff", detail: "Passes when the diff against the baseline can be read." },
  { kind: "changed_files", detail: "Passes when something differs from the baseline." },
];

const sameTarget = (a: CheckTargetDto, b: CheckTargetDto) =>
  a.type === "command" ? b.type === "command" && a.commandId === b.commandId : b.type === "builtin" && a.kind === b.kind;

const METHOD_RULE: Record<CriterionDto["verificationMethod"], string> = {
  automated: "Passes when every mapped check passes. Needs at least one mapped check.",
  manual: "Passes when a reviewer marks it passed. Mapped checks, if any, must pass too.",
  evidence_required: "Needs at least one mapped check that passes and a reviewer marking it passed.",
};

/**
 * The task's criteria against the selected run: which checks support each
 * one (chosen by the user, never inferred), each criterion's result with
 * every reason behind it, a reviewer's decision, and the verdict.
 */
export function CriteriaSection({ task, run }: { task: TaskDto; run: RunDto | null }) {
  const mappings = useCriterionChecks(task.id);
  const profiles = useProfiles(task.projectId);
  const finished = run !== null && !isActive(run);
  const evaluation = useEvaluation(finished ? run : null);
  const [mapping, setMapping] = useState<CriterionDto | null>(null);
  const [reviewing, setReviewing] = useState<CriterionDto | null>(null);
  const editable = task.status !== "archived";

  const targetsOf = (id: string) => mappings.data?.find((m) => m.criterionId === id)?.targets ?? [];
  const evalOf = (id: string) => evaluation.data?.criteria.find((c) => c.criterionId === id) ?? null;

  return (
    <section aria-labelledby="criteria-heading" className="grid gap-3">
      <div className="flex flex-wrap items-center gap-3">
        <h3 id="criteria-heading" className="text-subhead font-semibold">
          Acceptance criteria
        </h3>
        {finished && evaluation.data && <VerdictBadge verdict={evaluation.data.verdict} criteria={evaluation.data.criteria} />}
        <span className="text-caption text-muted-foreground">
          {run === null
            ? "Map checks to criteria; results appear once a run finishes."
            : finished
              ? `Against the run of ${formatTime(run.createdAt)} (${run.profileName}).`
              : "Results appear when the selected run finishes."}
        </span>
      </div>

      {mappings.isError && <p role="alert" className="text-refuted">{errorMessage(mappings.error)}</p>}
      {evaluation.isError && <p role="alert" className="text-refuted">{errorMessage(evaluation.error)}</p>}

      <ol aria-label="Criteria" className="grid gap-px overflow-hidden rounded-md border bg-border">
        {task.criteria.map((c, i) => (
          <CriterionRow
            key={c.id}
            index={i}
            criterion={c}
            targets={targetsOf(c.id)}
            profiles={profiles.data ?? []}
            evaluation={finished ? evalOf(c.id) : null}
            loading={finished && evaluation.isPending}
            editable={editable}
            onMap={() => setMapping(c)}
            onReview={finished && editable ? () => setReviewing(c) : null}
          />
        ))}
      </ol>

      {mapping && (
        <MappingDialog
          task={task}
          criterion={mapping}
          targets={targetsOf(mapping.id)}
          profiles={profiles.data ?? []}
          onClose={() => setMapping(null)}
        />
      )}
      {reviewing && run && (
        <ReviewDialog
          runId={run.id}
          criterion={reviewing}
          evaluation={evalOf(reviewing.id)}
          onClose={() => setReviewing(null)}
        />
      )}
    </section>
  );
}

function CriterionRow({
  index,
  criterion: c,
  targets,
  profiles,
  evaluation: e,
  loading,
  editable,
  onMap,
  onReview,
}: {
  index: number;
  criterion: CriterionDto;
  targets: CheckTargetDto[];
  profiles: ProfileDto[];
  evaluation: CriterionEvaluationDto | null;
  loading: boolean;
  editable: boolean;
  onMap: () => void;
  onReview: (() => void) | null;
}) {
  const outdated = e?.reasons.some((r) => r.code === "review_outdated") ?? false;
  return (
    <li className="grid gap-2 bg-panel px-4 py-3" aria-label={`Criterion ${index + 1}`}>
      <div className="flex items-start gap-3">
        <span className="w-5 shrink-0 text-right text-muted-foreground tabular">{index + 1}.</span>
        <div className="grid min-w-0 flex-1 gap-1">
          <p className="selectable">{c.description}</p>
          <p className="text-caption text-muted-foreground">
            {METHOD_LABEL[c.verificationMethod]}: {METHOD_RULE[c.verificationMethod]}
          </p>
        </div>
        {loading ? (
          <Skeleton className="h-5 w-20" />
        ) : e ? (
          <CriterionStatusBadge status={e.status} />
        ) : null}
      </div>

      <div className="ml-8 flex flex-wrap items-center gap-1.5">
        <span className="text-caption text-muted-foreground">Checks:</span>
        {(e?.checks ?? targets.map((t) => planned(t, profiles))).map((s, i) => (
          <CheckChip key={i} support={s} withResult={e !== null} />
        ))}
        {targets.length === 0 && <span className="text-caption text-muted-foreground">none mapped</span>}
        {editable && (
          <Button variant="ghost" size="xs" onClick={onMap}>
            <Link2 />
            {targets.length === 0 ? "Map checks" : "Edit"}
          </Button>
        )}
      </div>

      {e && e.reasons.length > 0 && (
        <ul className="ml-8 grid gap-0.5 text-caption" aria-label="Why">
          {e.reasons.map((r, i) => (
            <li
              key={i}
              className={cn(
                r.code === "check_failed" || r.code === "review_failed"
                  ? "text-refuted"
                  : r.code === "evidence_changed" || r.code === "review_outdated"
                    ? "text-caution"
                    : r.code === "check_passed" || r.code === "review_passed"
                      ? "text-muted-foreground"
                      : "text-foreground",
              )}
            >
              {r.message}
            </li>
          ))}
        </ul>
      )}

      {(e?.review || onReview) && (
        <div className="ml-8 flex flex-wrap items-center gap-2">
          {e?.review && (
            <p className={cn("min-w-0 flex-1 text-caption", outdated && "line-through opacity-70")}>
              <span className={e.review.outcome === "passed" ? "text-proven" : "text-refuted"}>
                Reviewed {e.review.outcome}
              </span>{" "}
              <span className="text-muted-foreground">{formatTime(e.review.reviewedAt)}:</span>{" "}
              <span className="selectable">{e.review.note}</span>
            </p>
          )}
          {onReview && (
            <Button variant="outline" size="xs" onClick={onReview}>
              <ClipboardCheck />
              {e?.review ? "Review again" : "Review"}
            </Button>
          )}
        </div>
      )}
    </li>
  );
}

/** A mapped check before any run is looked at. */
const planned = (t: CheckTargetDto, profiles: ProfileDto[]): CheckSupportDto => ({
  target: t,
  label: labelOf(t, profiles),
  checkId: null,
  status: null,
  evidenceIntact: null,
});

function CheckChip({ support: s, withResult }: { support: CheckSupportDto; withResult: boolean }) {
  const changed = s.evidenceIntact === false;
  return (
    <span
      className={cn(
        "inline-flex h-6 items-center gap-1.5 rounded-[3px] border px-1.5 text-caption",
        withResult && s.status === null && "hatch border-dashed text-muted-foreground",
      )}
    >
      {s.label}
      {withResult &&
        (s.status ? (
          <CheckStatusBadge status={s.status} />
        ) : (
          <span className="text-muted-foreground">not in this run</span>
        ))}
      {changed && <span className="hatch-strong rounded-[2px] px-1 text-caution">evidence changed</span>}
    </span>
  );
}

function labelOf(t: CheckTargetDto, profiles: ProfileDto[]): string {
  if (t.type === "builtin") return KIND_LABEL[t.kind];
  for (const p of profiles) {
    const c = p.commands.find((x) => x.id === t.commandId);
    if (c) return c.name;
  }
  return "Unknown command";
}

/* ------------------------------------------------------------------ */

function MappingDialog({
  task,
  criterion,
  targets,
  profiles,
  onClose,
}: {
  task: TaskDto;
  criterion: CriterionDto;
  targets: CheckTargetDto[];
  profiles: ProfileDto[];
  onClose: () => void;
}) {
  const save = useSetCriterionChecks(task.id);
  const [chosen, setChosen] = useState<CheckTargetDto[]>(targets);
  const has = (t: CheckTargetDto) => chosen.some((x) => sameTarget(x, t));
  const toggle = (t: CheckTargetDto, on: boolean) =>
    setChosen((prev) => (on ? (prev.some((x) => sameTarget(x, t)) ? prev : [...prev, t]) : prev.filter((x) => !sameTarget(x, t))));

  const submit = () =>
    save.mutate({ taskId: task.id, criterionId: criterion.id, targets: chosen }, { onSuccess: onClose });

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>Checks that support this criterion</DialogTitle>
          <DialogDescription>
            <span className="text-foreground">{criterion.description}</span>
            <br />
            Only the checks you pick count for it. A passing check that is not mapped says nothing about this criterion.
          </DialogDescription>
        </DialogHeader>

        <div className="grid max-h-[50vh] gap-4 overflow-y-auto">
          <fieldset className="grid gap-2">
            <legend className="mb-1 font-medium">Built in</legend>
            {BUILTINS.map((b) => {
              const t: CheckTargetDto = { type: "builtin", kind: b.kind };
              return (
                <TargetOption key={b.kind} label={KIND_LABEL[b.kind]} detail={b.detail} checked={has(t)} onChange={(on) => toggle(t, on)} />
              );
            })}
          </fieldset>
          {profiles.map((p) => (
            <fieldset key={p.id} className="grid gap-2">
              <legend className="mb-1 font-medium">{p.name}</legend>
              {p.commands.length === 0 && <p className="text-caption text-muted-foreground">No commands.</p>}
              {p.commands.map((c) => {
                const t: CheckTargetDto = { type: "command", commandId: c.id };
                return (
                  <TargetOption
                    key={c.id}
                    label={c.name}
                    detail={`${KIND_LABEL[c.kind]}: ${[c.program, ...c.args].join(" ")}`}
                    mono
                    checked={has(t)}
                    onChange={(on) => toggle(t, on)}
                  />
                );
              })}
            </fieldset>
          ))}
          {profiles.length === 0 && (
            <p className="text-caption text-muted-foreground">
              This project has no verification profiles yet. Add one with Edit profiles to map its commands.
            </p>
          )}
        </div>

        {save.isError && (
          <p role="alert" className="text-refuted">
            {errorMessage(save.error)}
          </p>
        )}
        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button onClick={submit} disabled={save.isPending}>
            Save mapping
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function TargetOption({
  label,
  detail,
  checked,
  mono,
  onChange,
}: {
  label: string;
  detail: string;
  checked: boolean;
  mono?: boolean;
  onChange: (on: boolean) => void;
}) {
  return (
    <Label className="flex items-start gap-3 rounded-md border p-2.5 font-normal has-data-checked:border-seal/60">
      <Checkbox checked={checked} onCheckedChange={(v) => onChange(v === true)} className="mt-0.5" aria-label={label} />
      <span className="grid min-w-0 gap-0.5">
        <span className="font-medium">{label}</span>
        <span className={cn("truncate text-caption text-muted-foreground", mono && "font-mono")}>{detail}</span>
      </span>
    </Label>
  );
}

/* ------------------------------------------------------------------ */

function ReviewDialog({
  runId,
  criterion,
  evaluation,
  onClose,
}: {
  runId: string;
  criterion: CriterionDto;
  evaluation: CriterionEvaluationDto | null;
  onClose: () => void;
}) {
  const review = useReviewCriterion();
  const [outcome, setOutcome] = useState<ReviewOutcome | null>(null);
  const [note, setNote] = useState("");
  const ready = outcome !== null && note.trim().length > 0;

  const submit = () => {
    if (!outcome) return;
    review.mutate({ runId, criterionId: criterion.id, outcome, note }, { onSuccess: onClose });
  };

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>Review this criterion</DialogTitle>
          <DialogDescription>
            <span className="text-foreground">{criterion.description}</span>
            <br />
            Your decision applies to this run only. A failed mapped check still fails the criterion whatever you decide.
          </DialogDescription>
        </DialogHeader>

        {evaluation && evaluation.checks.length > 0 && (
          <div className="flex flex-wrap gap-1.5">
            {evaluation.checks.map((s, i) => (
              <CheckChip key={i} support={s} withResult />
            ))}
          </div>
        )}

        <RadioGroup
          value={outcome ?? ""}
          onValueChange={(v) => setOutcome(v as ReviewOutcome)}
          className="grid grid-cols-2 gap-3"
          aria-label="Decision"
        >
          {(["passed", "failed"] as const).map((o) => (
            <Label key={o} className="flex items-center gap-2 rounded-md border p-3 font-normal has-data-checked:border-seal/60">
              <RadioGroupItem value={o} aria-label={o === "passed" ? "Passed" : "Failed"} />
              <span className={o === "passed" ? "text-proven" : "text-refuted"}>{o === "passed" ? "Passed" : "Failed"}</span>
            </Label>
          ))}
        </RadioGroup>

        <div className="grid gap-1.5">
          <Label htmlFor="review-note">What did you check? (required)</Label>
          <Textarea
            id="review-note"
            value={note}
            onChange={(e) => setNote(e.target.value)}
            placeholder="For example: opened the reset page, requested a link, it expired after 24 hours."
            rows={4}
            maxLength={4000}
          />
        </div>

        {review.isError && (
          <p role="alert" className="text-refuted">
            {errorMessage(review.error)}
          </p>
        )}
        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button onClick={submit} disabled={!ready || review.isPending}>
            Save review
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
