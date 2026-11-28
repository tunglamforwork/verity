import type { CriterionStatus, TaskStatus, VerificationMethod } from "../../lib/ipc";

const TASK_STATUS: Record<TaskStatus, { label: string; className: string }> = {
  draft: { label: "Draft", className: "bg-zinc-800 text-zinc-300" },
  active: { label: "Active", className: "bg-sky-500/15 text-sky-300" },
  completed: { label: "Completed", className: "bg-emerald-500/15 text-emerald-300" },
  archived: { label: "Archived", className: "bg-zinc-900 text-zinc-500" },
};

const CRITERION_STATUS: Record<CriterionStatus, { label: string; className: string }> = {
  passed: { label: "Passed", className: "bg-emerald-500/15 text-emerald-300" },
  failed: { label: "Failed", className: "bg-red-500/15 text-red-300" },
  unverified: { label: "Unverified", className: "bg-zinc-800 text-zinc-400" },
  inconclusive: { label: "Inconclusive", className: "bg-amber-500/15 text-amber-300" },
};

export const METHOD_LABEL: Record<VerificationMethod, string> = {
  automated: "Automated check",
  manual: "Manual review",
  evidence_required: "Evidence required",
};

const PILL = "inline-block rounded-full px-2 py-0.5 text-xs font-medium";

export function TaskStatusBadge({ status }: { status: TaskStatus }) {
  const { label, className } = TASK_STATUS[status];
  return <span className={`${PILL} ${className}`}>{label}</span>;
}

export function CriterionStatusBadge({ status }: { status: CriterionStatus }) {
  const { label, className } = CRITERION_STATUS[status];
  return <span className={`${PILL} ${className}`}>{label}</span>;
}
