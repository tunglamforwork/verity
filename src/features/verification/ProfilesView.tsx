import { useState, type FormEvent } from "react";
import { FileSearch, Plus, Save, ShieldAlert, Trash2, X } from "lucide-react";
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
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { Textarea } from "@/components/ui/textarea";
import { errorMessage, type CommandInput, type CommandKind, type ProfileDto } from "../../lib/ipc";
import { plural } from "../../lib/format";
import { ApprovalDialog, formatSeconds } from "./ApprovalDialog";
import { ApprovalBadge, KIND_LABEL } from "./badges";
import { useCreateProfile, useDeleteProfile, useProfiles, useSuggestProfile, useUpdateProfile } from "./api";

const COMMAND_KINDS: CommandKind[] = ["typecheck", "lint", "test", "build", "custom"];

interface Row {
  key: string;
  id?: string;
  name: string;
  kind: CommandKind;
  program: string;
  /** One argument per line. */
  args: string;
  workingDir: string;
  timeoutSecs: string;
}

interface Draft {
  /** `null` for a profile not saved yet. */
  profileId: string | null;
  name: string;
  rows: Row[];
  /** Where a suggestion came from, shown until it is saved. */
  sources?: string[];
}

let nextKey = 0;
const key = () => `row-${nextKey++}`;

const toRow = (c: CommandInput | ProfileDto["commands"][number]): Row => ({
  key: key(),
  id: c.id,
  name: c.name,
  kind: c.kind,
  program: c.program,
  args: c.args.join("\n"),
  workingDir: c.workingDir ?? "",
  timeoutSecs: String(c.timeoutSecs),
});

const emptyRow = (): Row => ({
  key: key(),
  name: "",
  kind: "test",
  program: "",
  args: "",
  workingDir: "",
  timeoutSecs: "600",
});

/** Lines are arguments, exactly; only empty lines are dropped. */
export const parseArgs = (text: string) => text.split(/\r?\n/).filter((line) => line !== "");

const toInput = (r: Row): CommandInput => ({
  ...(r.id ? { id: r.id } : {}),
  name: r.name.trim(),
  kind: r.kind,
  program: r.program.trim(),
  args: parseArgs(r.args),
  workingDir: r.workingDir.trim() === "" ? null : r.workingDir.trim(),
  timeoutSecs: Number.parseInt(r.timeoutSecs, 10) || 0,
});

/**
 * A project's verification profiles: the commands checks run, each approved
 * by hand before it can run. Suggestions from the repository's manifests
 * only fill the editor; nothing runs until it is saved and approved.
 */
export function ProfilesView({ projectId }: { projectId: string }) {
  const profiles = useProfiles(projectId);
  const suggest = useSuggestProfile();
  const [draft, setDraft] = useState<Draft | null>(null);
  const [approving, setApproving] = useState<string | null>(null);

  const list = profiles.data ?? [];
  const selectedId = draft?.profileId ?? null;
  const approvingProfile = list.find((p) => p.id === approving) ?? null;

  const open = (p: ProfileDto) => setDraft({ profileId: p.id, name: p.name, rows: p.commands.map(toRow) });

  const fromRepository = () =>
    suggest.mutate(projectId, {
      onSuccess: (s) => {
        if (s.commands.length === 0) {
          toast.info("Nothing recognized", {
            description: "No package.json scripts or Cargo.toml at the repository root. Add commands by hand.",
          });
          return;
        }
        setDraft({ profileId: null, name: s.name, rows: s.commands.map(toRow), sources: s.sources });
      },
      onError: (err) => toast.error(errorMessage(err)),
    });

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-5">
      <header className="flex items-start gap-4">
        <div className="min-w-0 flex-1">
          <h1 className="font-display text-title font-semibold">Verification profiles</h1>
          <p className="mt-1 max-w-[72ch] text-muted-foreground">
            The commands Verity runs to check a task, such as tests and builds. Every command needs your approval
            before its first run, and again whenever its program, arguments or folder change.
          </p>
        </div>
        <div className="flex shrink-0 gap-2">
          <Button variant="outline" onClick={fromRepository} disabled={suggest.isPending}>
            <FileSearch />
            Suggest from repository
          </Button>
          <Button onClick={() => setDraft({ profileId: null, name: "", rows: [emptyRow()] })}>
            <Plus />
            New profile
          </Button>
        </div>
      </header>

      <div className="grid grid-cols-[15rem_minmax(0,1fr)] gap-4">
        <nav aria-label="Profiles" className="grid content-start gap-1">
          {profiles.isPending ? (
            <Skeleton className="h-16" />
          ) : profiles.isError ? (
            <p role="alert" className="text-refuted">{errorMessage(profiles.error)}</p>
          ) : list.length === 0 ? (
            <p className="rounded-md border border-dashed px-3 py-4 text-muted-foreground">No profiles yet.</p>
          ) : (
            list.map((p) => {
              const unapproved = p.commands.filter((c) => !c.approved).length;
              return (
                <button
                  key={p.id}
                  type="button"
                  aria-current={p.id === selectedId ? "true" : undefined}
                  onClick={() => open(p)}
                  className={cn(
                    "rounded-md border px-3 py-2 text-left",
                    p.id === selectedId ? "border-seal/50 bg-seal/10" : "border-transparent hover:bg-accent",
                  )}
                >
                  <span className="block truncate font-medium">{p.name}</span>
                  <span className="mt-0.5 block text-caption text-muted-foreground">
                    {plural(p.commands.length, "command")}
                    {unapproved > 0 && <span className="text-caution">, {unapproved} need approval</span>}
                  </span>
                </button>
              );
            })
          )}
        </nav>

        {draft ? (
          <ProfileEditor
            key={draft.profileId ?? `new-${draft.name}`}
            projectId={projectId}
            draft={draft}
            saved={list.find((p) => p.id === draft.profileId) ?? null}
            onSaved={(p) => setDraft({ profileId: p.id, name: p.name, rows: p.commands.map(toRow) })}
            onApprove={(id) => setApproving(id)}
            onClose={() => setDraft(null)}
          />
        ) : (
          <div className="rounded-md border border-dashed px-6 py-10 text-center text-muted-foreground">
            Select a profile, start a new one, or let Verity suggest commands from the repository's package.json and
            Cargo.toml. Nothing runs from here.
          </div>
        )}
      </div>

      {approvingProfile && (
        <ApprovalDialog
          profile={approvingProfile}
          open={approving !== null}
          onOpenChange={(o) => !o && setApproving(null)}
          onApproved={() => toast.success("Commands approved")}
        />
      )}
    </div>
  );
}

function ProfileEditor({
  projectId,
  draft,
  saved,
  onSaved,
  onApprove,
  onClose,
}: {
  projectId: string;
  draft: Draft;
  saved: ProfileDto | null;
  onSaved: (p: ProfileDto) => void;
  onApprove: (profileId: string) => void;
  onClose: () => void;
}) {
  const create = useCreateProfile(projectId);
  const update = useUpdateProfile(projectId);
  const remove = useDeleteProfile(projectId);
  const [name, setName] = useState(draft.name);
  const [rows, setRows] = useState<Row[]>(draft.rows);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const error = create.error ?? update.error;
  const busy = create.isPending || update.isPending;

  const patch = (k: string, change: Partial<Row>) =>
    setRows((rs) => rs.map((r) => (r.key === k ? { ...r, ...change } : r)));

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const commands = rows.map(toInput);
    const done = (p: unknown) => {
      const profile = p as ProfileDto;
      onSaved(profile);
      const unapproved = profile.commands.filter((c) => !c.approved).length;
      toast.success("Profile saved", {
        description: unapproved > 0 ? `${plural(unapproved, "command")} need your approval before running.` : undefined,
      });
    };
    if (draft.profileId) update.mutate({ profileId: draft.profileId, name, commands }, { onSuccess: done });
    else create.mutate({ projectId, name, commands }, { onSuccess: done });
  };

  const approvalOf = (row: Row) => saved?.commands.find((c) => c.id === row.id) ?? null;
  const unapproved = saved?.commands.filter((c) => !c.approved).length ?? 0;

  return (
    <form onSubmit={submit} aria-label="Profile editor" className="grid min-w-0 content-start gap-4">
      {draft.sources && (
        <p className="hatch rounded-md border border-seal/40 px-3 py-2">
          Suggested from {draft.sources.join(" and ")}. Nothing has run. Check the commands, save, then approve them.
        </p>
      )}

      <div className="flex items-end gap-3">
        <div className="grid flex-1 gap-1.5">
          <Label htmlFor="profile-name">Name</Label>
          <Input id="profile-name" value={name} onChange={(e) => setName(e.target.value)} maxLength={100} required />
        </div>
        {saved && unapproved > 0 && (
          <Button type="button" variant="outline" onClick={() => onApprove(saved.id)}>
            <ShieldAlert />
            Review and approve
          </Button>
        )}
      </div>

      <ol className="grid gap-3" aria-label="Commands">
        {rows.map((r, i) => {
          const approval = approvalOf(r);
          return (
            <li key={r.key} className="grid gap-3 rounded-md border bg-panel p-3">
              <div className="flex items-center gap-2">
                <span className="w-5 text-right text-muted-foreground tabular">{i + 1}.</span>
                <Input
                  aria-label={`Name of command ${i + 1}`}
                  value={r.name}
                  onChange={(e) => patch(r.key, { name: e.target.value })}
                  placeholder="e.g. Unit tests"
                  maxLength={100}
                  className="flex-1"
                />
                <Select value={r.kind} onValueChange={(v) => patch(r.key, { kind: v as CommandKind })}>
                  <SelectTrigger size="sm" aria-label={`Kind of command ${i + 1}`} className="w-32">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent position="popper" align="start">
                    {COMMAND_KINDS.map((k) => (
                      <SelectItem key={k} value={k}>
                        {KIND_LABEL[k]}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
                {approval && <ApprovalBadge approved={approval.approved} />}
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label={`Remove command ${i + 1}`}
                  onClick={() => setRows((rs) => rs.filter((x) => x.key !== r.key))}
                >
                  <X />
                </Button>
              </div>
              <div className="grid grid-cols-[1fr_minmax(0,1fr)] gap-3 pl-7">
                <div className="grid gap-1.5">
                  <Label htmlFor={`${r.key}-program`} className="text-caption text-muted-foreground">
                    Program
                  </Label>
                  <Input
                    id={`${r.key}-program`}
                    value={r.program}
                    onChange={(e) => patch(r.key, { program: e.target.value })}
                    placeholder="pnpm, cargo, or a path"
                    className="font-mono"
                  />
                  <Label htmlFor={`${r.key}-dir`} className="mt-1 text-caption text-muted-foreground">
                    Folder inside the checkout
                  </Label>
                  <Input
                    id={`${r.key}-dir`}
                    value={r.workingDir}
                    onChange={(e) => patch(r.key, { workingDir: e.target.value })}
                    placeholder="top level"
                    className="font-mono"
                  />
                  <Label htmlFor={`${r.key}-timeout`} className="mt-1 text-caption text-muted-foreground">
                    Time limit in seconds
                    {Number.parseInt(r.timeoutSecs, 10) > 0 && ` (${formatSeconds(Number.parseInt(r.timeoutSecs, 10))})`}
                  </Label>
                  <Input
                    id={`${r.key}-timeout`}
                    type="number"
                    min={1}
                    max={21600}
                    value={r.timeoutSecs}
                    onChange={(e) => patch(r.key, { timeoutSecs: e.target.value })}
                    className="w-32 tabular"
                  />
                </div>
                <div className="grid content-start gap-1.5">
                  <Label htmlFor={`${r.key}-args`} className="text-caption text-muted-foreground">
                    Arguments, one per line, exactly as passed
                  </Label>
                  <Textarea
                    id={`${r.key}-args`}
                    value={r.args}
                    onChange={(e) => patch(r.key, { args: e.target.value })}
                    rows={4}
                    spellCheck={false}
                    placeholder={"run\ntest"}
                    className="font-mono text-caption"
                  />
                  <p className="text-caption text-muted-foreground">
                    No shell runs them: quotes, pipes and variables are passed literally.
                  </p>
                </div>
              </div>
            </li>
          );
        })}
      </ol>

      <div className="flex items-center gap-2">
        <Button type="button" variant="outline" size="sm" onClick={() => setRows((rs) => [...rs, emptyRow()])}>
          <Plus />
          Add command
        </Button>
        <span className="text-caption text-muted-foreground">
          The Git diff and changed-files checks always run first and need no command.
        </span>
      </div>

      {error && (
        <p role="alert" className="text-refuted">
          {errorMessage(error)}
        </p>
      )}

      <div className="flex items-center gap-2 border-t pt-4">
        <Button type="submit" disabled={busy}>
          <Save />
          Save profile
        </Button>
        <Button type="button" variant="ghost" onClick={onClose}>
          Close
        </Button>
        {saved && (
          <Button type="button" variant="ghost" className="ml-auto text-refuted" onClick={() => setConfirmDelete(true)}>
            <Trash2 />
            Delete
          </Button>
        )}
      </div>

      <AlertDialog open={confirmDelete} onOpenChange={setConfirmDelete}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Delete this profile?</AlertDialogTitle>
            <AlertDialogDescription>
              Past runs keep their own record of the commands they ran.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Keep profile</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              onClick={() =>
                saved &&
                remove.mutate(saved.id, {
                  onSuccess: () => {
                    toast.success("Profile deleted");
                    onClose();
                  },
                  onError: (err) => toast.error(errorMessage(err)),
                })
              }
            >
              Delete profile
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </form>
  );
}
