import { cn } from "@/lib/utils";
import type { CheckKind, CheckStatus, CriterionEvaluationDto, RunStatus, Verdict } from "../../lib/ipc";

/*
 * Same visual rule as the task badges: solid for a measured result, hatched
 * for anything not established (queued, skipped, not approved).
 */

const MARK =
  "inline-flex h-5 shrink-0 items-center gap-1.5 rounded-[3px] px-1.5 text-caption font-medium whitespace-nowrap";

const CHECK_STATUS: Record<CheckStatus, { label: string; className: string }> = {
  queued: { label: "Queued", className: "hatch border border-border text-muted-foreground" },
  running: { label: "Running", className: "bg-seal/15 text-seal" },
  passed: { label: "Passed", className: "bg-proven/15 text-proven" },
  failed: { label: "Failed", className: "bg-refuted/15 text-refuted" },
  timed_out: { label: "Timed out", className: "bg-refuted/15 text-refuted" },
  skipped: { label: "Skipped", className: "hatch border border-border text-muted-foreground" },
  cancelled: { label: "Cancelled", className: "hatch border border-caution/50 text-caution" },
};

/** A finished run is not a verdict: "Finished" says the checks ran, not that the work is right. */
const RUN_STATUS: Record<RunStatus, { label: string; className: string }> = {
  queued: { label: "Queued", className: "hatch border border-border text-muted-foreground" },
  running: { label: "Running", className: "bg-seal/15 text-seal" },
  completed: { label: "Finished", className: "border border-border text-foreground" },
  failed: { label: "Could not run", className: "bg-refuted/15 text-refuted" },
  cancelled: { label: "Cancelled", className: "hatch border border-caution/50 text-caution" },
};

export const KIND_LABEL: Record<CheckKind, string> = {
  git_diff: "Git diff",
  changed_files: "Changed files",
  typecheck: "Typecheck",
  lint: "Lint",
  test: "Tests",
  build: "Build",
  custom: "Custom",
};

function Pulse() {
  return (
    <span aria-hidden className="relative flex size-1.5">
      <span className="absolute inline-flex size-full animate-ping rounded-full bg-current opacity-60" />
      <span className="relative inline-flex size-1.5 rounded-full bg-current" />
    </span>
  );
}

export function CheckStatusBadge({ status }: { status: CheckStatus }) {
  const { label, className } = CHECK_STATUS[status];
  return (
    <span className={cn(MARK, className)}>
      {status === "running" && <Pulse />}
      {label}
    </span>
  );
}

export function RunStatusBadge({ status }: { status: RunStatus }) {
  const { label, className } = RUN_STATUS[status];
  return (
    <span className={cn(MARK, className)}>
      {status === "running" && <Pulse />}
      {label}
    </span>
  );
}

/** Approval is never implied: an unapproved command is hatched and amber. */
export function ApprovalBadge({ approved }: { approved: boolean }) {
  return approved ? (
    <span className={cn(MARK, "bg-proven/15 text-proven")}>Approved</span>
  ) : (
    <span className={cn(MARK, "hatch-strong border border-caution/50 text-caution")}>Needs approval</span>
  );
}

/**
 * The run's verdict. Verified is solid; Not verified is solid only when a
 * criterion actually failed (a measured result). When nothing failed but
 * nothing is established either, it is hatched, like Partially verified.
 */
export function VerdictBadge({ verdict, criteria }: { verdict: Verdict; criteria: CriterionEvaluationDto[] }) {
  const failed = criteria.some((c) => c.status === "failed");
  const { label, className } =
    verdict === "verified"
      ? { label: "Verified", className: "bg-proven/15 text-proven" }
      : verdict === "partially_verified"
        ? { label: "Partially verified", className: "hatch border border-caution/50 text-caution" }
        : failed
          ? { label: "Not verified", className: "bg-refuted/15 text-refuted" }
          : { label: "Not verified", className: "hatch border border-border text-muted-foreground" };
  return (
    <span className={cn(MARK, className)} data-testid="verdict">
      {label}
    </span>
  );
}
