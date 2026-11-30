import { useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import { AGENT_TYPES, errorMessage, type AgentType, type WorktreeDto } from "../../lib/ipc";
import { AGENT_LABEL } from "../../lib/format";
import { AttributionBadge } from "../tasks/badges";
import { useStartSession } from "./api";

/**
 * Link a session by hand, for an agent Verity cannot detect. The folder
 * decides attribution: the task's worktree records high, the project folder
 * low. Both choices say so before the person commits.
 */
export function LinkSessionDialog({
  open,
  onOpenChange,
  taskId,
  projectRoot,
  worktree,
  onLinked,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  taskId: string;
  projectRoot: string;
  worktree: WorktreeDto | null;
  onLinked: (sessionId: string) => void;
}) {
  const start = useStartSession();
  const usableWorktree = worktree && !worktree.missing ? worktree : null;
  const [agent, setAgent] = useState<AgentType>("claude_code");
  const [folder, setFolder] = useState<"worktree" | "project">(usableWorktree ? "worktree" : "project");
  const [externalId, setExternalId] = useState("");

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const workingDirectory = folder === "worktree" && usableWorktree ? usableWorktree.path : projectRoot;
    start.mutate(
      {
        taskId,
        agentType: agent,
        workingDirectory,
        externalId: externalId.trim() || undefined,
      },
      {
        onSuccess: (s) => {
          onLinked(s.id);
          onOpenChange(false);
        },
      },
    );
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <form onSubmit={submit} className="grid gap-5">
          <DialogHeader>
            <DialogTitle>Link a session by hand</DialogTitle>
            <DialogDescription>
              Record that an agent is working on this task. Verity will capture changes in the folder you choose.
            </DialogDescription>
          </DialogHeader>

          <fieldset className="grid gap-2">
            <legend className="mb-2 font-medium">Agent</legend>
            <RadioGroup
              value={agent}
              onValueChange={(v) => setAgent(v as AgentType)}
              className="flex gap-4"
              aria-label="Agent"
            >
              {AGENT_TYPES.map((t) => (
                <Label key={t} className="flex items-center gap-2 font-normal">
                  <RadioGroupItem value={t} />
                  {AGENT_LABEL[t]}
                </Label>
              ))}
            </RadioGroup>
          </fieldset>

          <fieldset className="grid gap-2">
            <legend className="mb-2 font-medium">Folder</legend>
            <RadioGroup
              value={folder}
              onValueChange={(v) => setFolder(v as "worktree" | "project")}
              aria-label="Folder"
            >
              <FolderChoice
                value="worktree"
                title="Task worktree"
                path={usableWorktree?.path ?? "Create a worktree first to use this option."}
                disabled={!usableWorktree}
                attribution="high"
              />
              <FolderChoice value="project" title="Project folder" path={projectRoot} attribution="low" />
            </RadioGroup>
          </fieldset>

          <div className="grid gap-1.5">
            <Label htmlFor="external-id">
              Agent session id <span className="font-normal text-muted-foreground">(optional)</span>
            </Label>
            <Input
              id="external-id"
              value={externalId}
              onChange={(e) => setExternalId(e.target.value)}
              maxLength={200}
              className="font-mono"
              placeholder="As the agent reports it"
            />
          </div>

          {start.isError && (
            <p role="alert" className="text-refuted">
              {errorMessage(start.error)}
            </p>
          )}

          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={start.isPending}>
              Link session
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function FolderChoice({
  value,
  title,
  path,
  disabled,
  attribution,
}: {
  value: string;
  title: string;
  path: string;
  disabled?: boolean;
  attribution: "high" | "low";
}) {
  return (
    <Label
      className={`flex items-start gap-3 rounded-md border p-3 font-normal has-data-checked:border-seal/60 ${
        disabled ? "opacity-50" : ""
      }`}
    >
      <RadioGroupItem value={value} disabled={disabled} className="mt-0.5" aria-label={title} />
      <span className="grid min-w-0 flex-1 gap-1">
        <span className="flex items-center justify-between gap-2">
          <span className="font-medium">{title}</span>
          <AttributionBadge attribution={attribution} />
        </span>
        <span className="truncate font-mono text-caption text-muted-foreground" title={path}>
          {path}
        </span>
      </span>
    </Label>
  );
}
