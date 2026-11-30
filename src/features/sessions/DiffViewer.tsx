import { useMemo, useState } from "react";
import { FileWarning } from "lucide-react";
import { cn } from "@/lib/utils";
import { Skeleton } from "@/components/ui/skeleton";
import { errorMessage, type ChangeSetDto, type ChangedFileDto } from "../../lib/ipc";
import { CHANGE_LABEL, CHANGE_LETTER, splitPath } from "../../lib/format";
import { parseUnifiedDiff, type FileDiff } from "./diff";
import { useDiff } from "./api";

const KIND_COLOR: Record<ChangedFileDto["kind"], string> = {
  added: "text-proven",
  modified: "text-seal",
  deleted: "text-refuted",
  renamed: "text-caution",
  copied: "text-caution",
  type_changed: "text-caution",
};

/** Lines drawn per file before asking; a generated file can hold tens of thousands. */
const LINE_BUDGET = 1500;

/** The files of one change set, and the patch of the selected file. */
export function ChangeSetView({ changeSet }: { changeSet: ChangeSetDto }) {
  const diff = useDiff(changeSet.id);
  const parsed = useMemo(() => (diff.data ? parseUnifiedDiff(diff.data) : []), [diff.data]);
  const [selected, setSelected] = useState<string | null>(changeSet.files[0]?.path ?? null);
  const current = changeSet.files.find((f) => f.path === selected) ?? changeSet.files[0];

  if (changeSet.files.length === 0) {
    return (
      <p className="rounded-md border border-dashed px-4 py-6 text-center text-muted-foreground">
        No changes against the baseline in this capture.
      </p>
    );
  }

  const added = changeSet.files.reduce((n, f) => n + (f.additions ?? 0), 0);
  const deleted = changeSet.files.reduce((n, f) => n + (f.deletions ?? 0), 0);

  return (
    <div className="grid min-h-[24rem] grid-cols-[minmax(14rem,18rem)_minmax(0,1fr)] overflow-hidden rounded-md border bg-panel">
      <div className="flex min-h-0 flex-col border-r">
        <p className="flex items-center justify-between border-b px-3 py-2 text-caption text-muted-foreground">
          <span>
            {changeSet.files.length} {changeSet.files.length === 1 ? "file" : "files"}
          </span>
          <span className="tabular font-mono">
            <span className="text-proven">+{added}</span>{" "}
            <span className="text-refuted">−{deleted}</span>
          </span>
        </p>
        <ul
          role="listbox"
          aria-label="Changed files"
          className="max-h-[32rem] flex-1 overflow-y-auto py-1"
          onKeyDown={(e) => {
            if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
            e.preventDefault();
            const i = changeSet.files.findIndex((f) => f.path === current?.path);
            const next = changeSet.files[i + (e.key === "ArrowDown" ? 1 : -1)];
            if (next) {
              setSelected(next.path);
              document.getElementById(fileOptionId(changeSet.id, next.path))?.focus();
            }
          }}
        >
          {changeSet.files.map((f) => {
            const { dir, name } = splitPath(f.path);
            const active = f.path === current?.path;
            return (
              <li
                key={f.path}
                id={fileOptionId(changeSet.id, f.path)}
                role="option"
                aria-selected={active}
                tabIndex={active ? 0 : -1}
                onClick={() => setSelected(f.path)}
                title={f.oldPath ? `${f.oldPath} → ${f.path}` : f.path}
                className={cn(
                  "mx-1 flex items-center gap-2 rounded-[3px] px-2 py-1 outline-none focus-visible:ring-2 focus-visible:ring-ring",
                  active ? "bg-seal/15" : "hover:bg-accent",
                )}
              >
                <span
                  className={cn("w-3 shrink-0 text-center font-mono text-caption font-semibold", KIND_COLOR[f.kind])}
                  aria-label={CHANGE_LABEL[f.kind]}
                >
                  {CHANGE_LETTER[f.kind]}
                </span>
                <span className="min-w-0 flex-1 truncate">
                  <span className="text-foreground">{name}</span>
                  {dir && <span className="ml-1.5 text-caption text-muted-foreground">{dir}</span>}
                </span>
                <span className="tabular shrink-0 font-mono text-caption text-muted-foreground">
                  {f.additions === null ? "bin" : `+${f.additions} −${f.deletions}`}
                </span>
              </li>
            );
          })}
        </ul>
      </div>

      <div className="min-w-0">
        {diff.isPending ? (
          <div className="space-y-2 p-4">
            <Skeleton className="h-4 w-1/3" />
            <Skeleton className="h-4 w-full" />
            <Skeleton className="h-4 w-5/6" />
          </div>
        ) : diff.isError ? (
          <p role="alert" className="p-4 text-refuted">
            {errorMessage(diff.error)}
          </p>
        ) : current ? (
          <FilePatch
            key={`${changeSet.id}:${current.path}`}
            file={current}
            patch={parsed.find((p) => p.path === current.path || p.oldPath === current.path)}
          />
        ) : null}
      </div>
    </div>
  );
}

const fileOptionId = (changeSetId: string, path: string) => `cs-${changeSetId}-${path}`;

function FilePatch({ file, patch }: { file: ChangedFileDto; patch: FileDiff | undefined }) {
  const [budget, setBudget] = useState(LINE_BUDGET);
  const total = patch?.hunks.reduce((n, h) => n + h.lines.length + 1, 0) ?? 0;

  return (
    <div className="flex h-full max-h-[34rem] flex-col">
      <p className="flex items-center gap-2 border-b px-3 py-2 text-caption">
        <span className="selectable truncate font-mono text-foreground">
          {file.oldPath ? `${file.oldPath} → ${file.path}` : file.path}
        </span>
        <span className="ml-auto shrink-0 text-muted-foreground">{CHANGE_LABEL[file.kind]}</span>
      </p>
      {!patch || file.additions === null || patch.binary || patch.hunks.length === 0 ? (
        <p className="flex items-center gap-2 p-4 text-muted-foreground">
          <FileWarning className="size-4" />
          {file.additions === null || patch?.binary
            ? "Binary file. Its content is not shown."
            : "No line changes (mode or rename only)."}
        </p>
      ) : (
        <div className="min-h-0 flex-1 overflow-auto">
          <table className="selectable w-full border-collapse font-mono text-caption leading-5">
            <tbody>
              {renderLines(patch, budget)}
            </tbody>
          </table>
          {total > budget && (
            <button
              type="button"
              onClick={() => setBudget((b) => b + LINE_BUDGET * 4)}
              className="m-3 rounded-[3px] border px-2 py-1 text-caption text-muted-foreground hover:bg-accent hover:text-foreground"
            >
              Show {Math.min(total - budget, LINE_BUDGET * 4)} more lines of {total - budget} hidden
            </button>
          )}
        </div>
      )}
    </div>
  );
}

function renderLines(patch: FileDiff, budget: number) {
  const rows: React.ReactNode[] = [];
  let used = 0;
  for (const [h, hunk] of patch.hunks.entries()) {
    if (used >= budget) break;
    rows.push(
      <tr key={`h${h}`} className="bg-seal/8 text-muted-foreground">
        <td colSpan={4} className="px-3 py-0.5">
          {hunk.header}
        </td>
      </tr>,
    );
    used++;
    for (const [i, line] of hunk.lines.entries()) {
      if (used++ >= budget) break;
      const tone =
        line.kind === "add"
          ? "bg-diff-add"
          : line.kind === "del"
            ? "bg-diff-del"
            : line.kind === "note"
              ? "text-muted-foreground italic"
              : "";
      rows.push(
        <tr key={`${h}:${i}`} className={tone}>
          <td className="w-12 select-none border-r border-border/60 px-2 text-right align-top text-muted-foreground/70">
            {line.oldLine ?? ""}
          </td>
          <td className="w-12 select-none border-r border-border/60 px-2 text-right align-top text-muted-foreground/70">
            {line.newLine ?? ""}
          </td>
          <td
            className={cn(
              "w-5 select-none text-center align-top",
              line.kind === "add" && "text-proven",
              line.kind === "del" && "text-refuted",
            )}
          >
            {line.kind === "add" ? "+" : line.kind === "del" ? "−" : ""}
          </td>
          <td className="pr-4 whitespace-pre">{line.text}</td>
        </tr>,
      );
    }
  }
  return rows;
}
