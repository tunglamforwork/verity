import { useState, type ClipboardEvent, type FormEvent } from "react";
import { ArrowDown, ArrowUp, Plus, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  errorMessage,
  type CriterionInput,
  type TaskDto,
  type VerificationMethod,
} from "../../lib/ipc";
import { useNavigation } from "../../lib/navigation";
import { METHOD_LABEL } from "./badges";
import { useCreateTask, useUpdateTask } from "./api";
import { splitCriteria } from "./splitCriteria";

// Mirrors the limits enforced by the domain layer (which stays authoritative).
const MAX_TITLE = 200;
const MAX_DESCRIPTION = 10_000;
const MAX_CRITERION = 2_000;
const MAX_CRITERIA = 50;

interface Row {
  /** Stable React key; unrelated to the criterion's persisted id. */
  key: string;
  /** Present when editing an existing criterion, so its identity survives the edit. */
  id?: string;
  description: string;
  verificationMethod: VerificationMethod;
}

const newRow = (): Row => ({
  key: crypto.randomUUID(),
  description: "",
  verificationMethod: "automated",
});

const FIELD =
  "w-full rounded-[4px] border border-input bg-panel px-2.5 py-1.5 text-body text-foreground placeholder:text-muted-foreground/70 focus-visible:border-seal focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-seal/30";

/** Create a task (pass `projectId`) or edit one (pass `task`). */
export function TaskForm({ projectId, task }: { projectId: string; task?: TaskDto }) {
  const replace = useNavigation((s) => s.replace);
  const back = useNavigation((s) => s.back);
  const create = useCreateTask();
  const update = useUpdateTask();
  const mutation = task ? update : create;

  const [title, setTitle] = useState(task?.title ?? "");
  const [description, setDescription] = useState(task?.description ?? "");
  const [rows, setRows] = useState<Row[]>(() =>
    task && task.criteria.length > 0
      ? task.criteria.map((c) => ({
          key: c.id,
          id: c.id,
          description: c.description,
          verificationMethod: c.verificationMethod,
        }))
      : [newRow()],
  );

  const patchRow = (key: string, patch: Partial<Row>) =>
    setRows((rs) => rs.map((r) => (r.key === key ? { ...r, ...patch } : r)));

  const move = (index: number, delta: -1 | 1) =>
    setRows((rs) => {
      const target = index + delta;
      if (target < 0 || target >= rs.length) return rs;
      const next = [...rs];
      [next[index], next[target]] = [next[target], next[index]];
      return next;
    });

  /**
   * Pasting a list (numbered, bulleted, or one per line) adds one criterion per
   * item. A blank row is filled in place; otherwise the items follow the row.
   * Single-line pastes are left to the browser.
   */
  const pasteInto = (key: string, e: ClipboardEvent<HTMLInputElement>) => {
    const items = splitCriteria(e.clipboardData.getData("text"));
    if (items.length < 2) return;
    e.preventDefault();
    setRows((rs) => {
      const at = rs.findIndex((r) => r.key === key);
      if (at < 0) return rs;
      const current = rs[at];
      const fillsCurrent = current.description.trim() === "";
      const room = MAX_CRITERIA - rs.length + (fillsCurrent ? 1 : 0);
      const added: Row[] = items.slice(0, Math.max(room, 0)).map((d) => ({
        ...newRow(),
        description: d.slice(0, MAX_CRITERION),
        verificationMethod: current.verificationMethod,
      }));
      const next = [...rs];
      next.splice(fillsCurrent ? at : at + 1, fillsCurrent ? 1 : 0, ...added);
      return next;
    });
  };

  // Rows left blank are ignored rather than reported as errors.
  const criteria: CriterionInput[] = rows
    .filter((r) => r.description.trim() !== "")
    .map((r) => ({
      id: r.id,
      description: r.description.trim(),
      verificationMethod: r.verificationMethod,
    }));

  // An active task must keep at least one criterion.
  const needsCriterion = task?.status === "active" && criteria.length === 0;
  const canSubmit = title.trim() !== "" && !needsCriterion && !mutation.isPending;

  const submit = (e: FormEvent | React.KeyboardEvent) => {
    e.preventDefault();
    if (!canSubmit) return;
    if (task) {
      // Editing was opened from the task, so going back lands on it.
      update.mutate({ taskId: task.id, title, description, criteria }, { onSuccess: back });
    } else {
      // The form is done with: the new task takes its place in history.
      const onSuccess = (saved: TaskDto) => replace({ kind: "task", taskId: saved.id });
      create.mutate({ projectId, title, description, criteria }, { onSuccess });
    }
  };


  return (
    <form
      onSubmit={submit}
      onKeyDown={(e) => {
        // Ctrl+Enter saves from any field, as in most desktop editors.
        if (e.key === "Enter" && e.ctrlKey) submit(e);
      }}
      className="max-w-3xl"
    >
      <h1 className="font-display text-title font-semibold">{task ? "Edit task" : "New task"}</h1>
      <p className="mt-1 text-muted-foreground">
        Describe the work and define what “done” means before an agent starts.
      </p>

      <label className="mt-6 block font-medium" htmlFor="task-title">
        Title
      </label>
      <input
        id="task-title"
        value={title}
        onChange={(e) => setTitle(e.target.value)}
        maxLength={MAX_TITLE}
        placeholder="e.g. Add password reset flow"
        autoFocus
        className={`mt-1 ${FIELD}`}
      />

      <label className="mt-5 block font-medium" htmlFor="task-description">
        Description <span className="font-normal text-muted-foreground">(optional)</span>
      </label>
      <textarea
        id="task-description"
        value={description}
        onChange={(e) => setDescription(e.target.value)}
        maxLength={MAX_DESCRIPTION}
        rows={5}
        placeholder="Context, constraints, and anything the agent should know."
        className={`mt-1 ${FIELD}`}
      />

      <fieldset className="mt-6">
        <legend className="font-medium">Acceptance criteria</legend>
        <p className="mt-1 text-caption text-muted-foreground">
          Each criterion is a specific outcome that can be checked. A task needs at least one
          before it can start. Paste a numbered or bulleted list into a criterion to split it into
          separate rows.
        </p>
        <ol className="mt-3 space-y-2">
          {rows.map((row, i) => (
            <li key={row.key} className="flex items-start gap-2">
              <span className="tabular mt-2 w-5 shrink-0 text-right text-caption text-muted-foreground">{i + 1}.</span>
              <div className="flex-1 space-y-1.5">
                <input
                  aria-label={`Criterion ${i + 1}`}
                  value={row.description}
                  onChange={(e) => patchRow(row.key, { description: e.target.value })}
                  onPaste={(e) => pasteInto(row.key, e)}
                  maxLength={MAX_CRITERION}
                  placeholder="e.g. Submitting an unknown email shows no account hint"
                  className={FIELD}
                />
                <Select
                  value={row.verificationMethod}
                  onValueChange={(v) =>
                    patchRow(row.key, { verificationMethod: v as VerificationMethod })
                  }
                >
                  <SelectTrigger
                    size="sm"
                    aria-label={`Verification method for criterion ${i + 1}`}
                    className="text-caption text-muted-foreground"
                  >
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent position="popper" align="start">
                    {(Object.keys(METHOD_LABEL) as VerificationMethod[]).map((m) => (
                      <SelectItem key={m} value={m}>
                        {METHOD_LABEL[m]}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
              <div className="mt-1 flex shrink-0">
                <IconButton label="Move up" disabled={i === 0} onClick={() => move(i, -1)}>
                  <ArrowUp className="size-4" />
                </IconButton>
                <IconButton
                  label="Move down"
                  disabled={i === rows.length - 1}
                  onClick={() => move(i, 1)}
                >
                  <ArrowDown className="size-4" />
                </IconButton>
                <IconButton
                  label="Remove criterion"
                  onClick={() => setRows((rs) => rs.filter((r) => r.key !== row.key))}
                >
                  <X className="size-4" />
                </IconButton>
              </div>
            </li>
          ))}
        </ol>
        <button
          type="button"
          onClick={() => setRows((rs) => [...rs, newRow()])}
          disabled={rows.length >= MAX_CRITERIA}
          className="mt-3 flex items-center gap-1.5 rounded px-1 text-seal hover:underline disabled:opacity-50"
        >
          <Plus className="size-4" />
          Add criterion
        </button>
        {task && task.criteria.length > 0 && (
          <p className="mt-2 text-caption text-muted-foreground">
            Changing a criterion’s wording or method resets its status to Unverified.
          </p>
        )}
      </fieldset>

      {needsCriterion && (
        <p role="alert" className="mt-4 text-caution">
          An active task needs at least one acceptance criterion.
        </p>
      )}
      {mutation.isError && (
        <p role="alert" className="mt-4 text-refuted">
          {errorMessage(mutation.error)}
        </p>
      )}

      <div className="mt-6 flex items-center gap-2 border-t pt-4">
        <Button type="submit" disabled={!canSubmit} title="Ctrl+Enter">
          {task ? "Save changes" : "Create task"}
        </Button>
        <Button type="button" variant="ghost" onClick={back} title="Esc">
          Cancel
        </Button>
        <span className="ml-auto text-caption text-muted-foreground">Ctrl+Enter to save, Esc to cancel</span>
      </div>
    </form>
  );
}

function IconButton({
  label,
  onClick,
  disabled,
  children,
}: {
  label: string;
  onClick: () => void;
  disabled?: boolean;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={onClick}
      disabled={disabled}
      className="rounded-[4px] p-1.5 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-30 disabled:hover:bg-transparent"
    >
      {children}
    </button>
  );
}
