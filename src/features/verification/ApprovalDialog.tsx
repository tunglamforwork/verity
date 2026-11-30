import { ShieldAlert } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { errorMessage, toIpcError, type ProfileCommandDto, type ProfileDto } from "../../lib/ipc";
import { KIND_LABEL } from "./badges";
import { useApproveProfile } from "./api";

/**
 * First-run approval: shows exactly what each command will execute (the
 * program, every argument as its own token, the folder and the time limit)
 * and approves that and nothing else. The hash sent back is the one shown,
 * so a command edited in the meantime is refused, not silently approved.
 */
export function ApprovalDialog({
  profile,
  open,
  onOpenChange,
  onApproved,
}: {
  profile: ProfileDto;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Called after every command of the profile is approved. */
  onApproved?: () => void;
}) {
  const approve = useApproveProfile(profile.projectId);
  const pending = profile.commands.filter((c) => !c.approved);
  const outdated = approve.isError && toIpcError(approve.error).code === "approval_outdated";

  const submit = () =>
    approve.mutate(
      { profileId: profile.id, approvals: pending.map((c) => ({ commandId: c.id, hash: c.hash })) },
      {
        onSuccess: () => {
          onOpenChange(false);
          onApproved?.();
        },
      },
    );

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>Approve commands before they run</DialogTitle>
          <DialogDescription>
            Profile <span className="font-medium text-foreground">{profile.name}</span>. These commands run with your
            permissions in the checkout you choose. Verity limits their time and ends their processes, but it does not
            sandbox them. Approve only what you would run yourself.
          </DialogDescription>
        </DialogHeader>

        {pending.length === 0 ? (
          <p className="text-muted-foreground">Every command of this profile is already approved.</p>
        ) : (
          <ol className="grid max-h-[50vh] gap-3 overflow-y-auto" aria-label="Commands to approve">
            {pending.map((c) => (
              <CommandReview key={c.id} command={c} />
            ))}
          </ol>
        )}

        {approve.isError && (
          <p role="alert" className="text-refuted">
            {outdated
              ? "A command changed since this list was shown. The list has been refreshed; review it again."
              : errorMessage(approve.error)}
          </p>
        )}

        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button onClick={submit} disabled={approve.isPending || pending.length === 0}>
            <ShieldAlert />
            Approve {pending.length === 1 ? "this command" : `${pending.length} commands`}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function CommandReview({ command: c }: { command: ProfileCommandDto }) {
  return (
    <li className="grid gap-2 rounded-md border bg-panel px-4 py-3">
      <p className="flex items-center gap-2">
        <span className="font-medium">{c.name}</span>
        <span className="text-caption text-muted-foreground">{KIND_LABEL[c.kind]}</span>
      </p>
      <dl className="grid grid-cols-[6.5rem_minmax(0,1fr)] gap-x-3 gap-y-1.5">
        <dt className="text-muted-foreground">Program</dt>
        <dd className="selectable font-mono text-caption leading-5 break-all" data-testid="approval-program">
          {c.program}
        </dd>
        <dt className="text-muted-foreground">Arguments</dt>
        <dd>
          {c.args.length === 0 ? (
            <span className="text-muted-foreground">none</span>
          ) : (
            <ol className="flex flex-wrap gap-1" aria-label={`Arguments of ${c.name}`}>
              {c.args.map((a, i) => (
                // One token per argument; borders make spaces inside an argument visible.
                <li key={i} className="selectable rounded-[3px] border bg-background px-1.5 font-mono text-caption whitespace-pre">
                  {a}
                </li>
              ))}
            </ol>
          )}
        </dd>
        <dt className="text-muted-foreground">Folder</dt>
        <dd className="font-mono text-caption leading-5">{c.workingDir ?? "checkout root"}</dd>
        <dt className="text-muted-foreground">Time limit</dt>
        <dd>{formatSeconds(c.timeoutSecs)}</dd>
        <dt className="text-muted-foreground">Hash</dt>
        <dd className="selectable font-mono text-caption text-muted-foreground" title={c.hash}>
          {c.hash.slice(0, 16)}…
        </dd>
      </dl>
    </li>
  );
}

export function formatSeconds(secs: number): string {
  if (secs < 60) return `${secs} s`;
  if (secs % 3600 === 0) return `${secs / 3600} h`;
  if (secs % 60 === 0) return `${secs / 60} min`;
  return `${Math.floor(secs / 60)} min ${secs % 60} s`;
}
