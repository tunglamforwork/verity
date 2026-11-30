import { cn } from "@/lib/utils";
import type {
  AttributionConfidence,
  CriterionStatus,
  SessionStatus,
  TaskStatus,
  VerificationMethod,
} from "../../lib/ipc";

/*
 * Status marks. The visual rule: a solid tint is a measured fact; a hatched
 * mark (`hatch`) is something not established (unverified, inconclusive,
 * low attribution). Never draw an unproven state as solid.
 */

const MARK =
  "inline-flex h-5 shrink-0 items-center gap-1.5 rounded-[3px] px-1.5 text-caption font-medium whitespace-nowrap";

const TASK_STATUS: Record<TaskStatus, { label: string; className: string }> = {
  draft: { label: "Draft", className: "border border-border text-muted-foreground" },
  active: { label: "Active", className: "bg-seal/15 text-seal" },
  completed: { label: "Completed", className: "bg-proven/15 text-proven" },
  archived: { label: "Archived", className: "text-muted-foreground/70" },
};

const CRITERION_STATUS: Record<CriterionStatus, { label: string; className: string }> = {
  passed: { label: "Passed", className: "bg-proven/15 text-proven" },
  failed: { label: "Failed", className: "bg-refuted/15 text-refuted" },
  unverified: { label: "Unverified", className: "hatch border border-border text-muted-foreground" },
  inconclusive: { label: "Inconclusive", className: "hatch border border-caution/40 text-caution" },
};

const SESSION_STATUS: Record<SessionStatus, { label: string; className: string }> = {
  running: { label: "Running", className: "bg-seal/15 text-seal" },
  completed: { label: "Ended", className: "border border-border text-muted-foreground" },
  failed: { label: "Failed", className: "bg-refuted/15 text-refuted" },
  interrupted: { label: "Interrupted", className: "bg-caution/15 text-caution" },
};

export const METHOD_LABEL: Record<VerificationMethod, string> = {
  automated: "Automated check",
  manual: "Manual review",
  evidence_required: "Evidence required",
};

export function TaskStatusBadge({ status }: { status: TaskStatus }) {
  const { label, className } = TASK_STATUS[status];
  return <span className={cn(MARK, className)}>{label}</span>;
}

export function CriterionStatusBadge({ status }: { status: CriterionStatus }) {
  const { label, className } = CRITERION_STATUS[status];
  return <span className={cn(MARK, className)}>{label}</span>;
}

export function SessionStatusBadge({ status }: { status: SessionStatus }) {
  const { label, className } = SESSION_STATUS[status];
  return (
    <span className={cn(MARK, className)}>
      {status === "running" && (
        <span aria-hidden className="relative flex size-1.5">
          <span className="absolute inline-flex size-full animate-ping rounded-full bg-current opacity-60" />
          <span className="relative inline-flex size-1.5 rounded-full bg-current" />
        </span>
      )}
      {label}
    </span>
  );
}

/** Never shown as stronger than it is: low attribution is always hatched and amber. */
export function AttributionBadge({ attribution }: { attribution: AttributionConfidence }) {
  return attribution === "high" ? (
    <span className={cn(MARK, "bg-proven/15 text-proven")}>High attribution</span>
  ) : (
    <span className={cn(MARK, "hatch-strong border border-caution/50 text-caution")}>
      Low attribution
    </span>
  );
}
