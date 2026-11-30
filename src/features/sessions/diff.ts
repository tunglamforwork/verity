/**
 * Split the unified patch `change_set_diff` returns (Git's `diff --git`
 * format) into files, hunks and numbered lines for display. Display only:
 * the patch text itself stays the evidence.
 */

export type DiffLineKind = "context" | "add" | "del" | "note";

export interface DiffLine {
  kind: DiffLineKind;
  text: string;
  /** Line number in the baseline; `null` for added lines and notes. */
  oldLine: number | null;
  /** Line number in the snapshot; `null` for deleted lines and notes. */
  newLine: number | null;
}

export interface DiffHunk {
  header: string;
  lines: DiffLine[];
}

export interface FileDiff {
  /** Path in the snapshot (`/`-separated); the old path for deletions. */
  path: string;
  oldPath: string | null;
  binary: boolean;
  hunks: DiffHunk[];
}

const HUNK = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/;

/** `a/src/x.rs` → `src/x.rs`; Git quotes paths with unusual characters. */
function stripPrefix(raw: string): string | null {
  let s = raw.trim();
  if (s === "/dev/null") return null;
  if (s.startsWith('"') && s.endsWith('"')) s = unquote(s.slice(1, -1));
  return s.replace(/^[ab]\//, "");
}

/** Undo Git's C-style quoting, including octal-escaped UTF-8 bytes. */
function unquote(s: string): string {
  const bytes: number[] = [];
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (c !== "\\") {
      bytes.push(...new TextEncoder().encode(c));
      continue;
    }
    const next = s[++i];
    if (/[0-7]/.test(next)) {
      bytes.push(parseInt(s.slice(i, i + 3), 8));
      i += 2;
    } else {
      const map: Record<string, string> = { n: "\n", t: "\t", '"': '"', "\\": "\\" };
      bytes.push(...new TextEncoder().encode(map[next] ?? next));
    }
  }
  return new TextDecoder().decode(new Uint8Array(bytes));
}

/** Paths from `diff --git a/x b/y`, used when there are no ---/+++ lines (binary, mode-only, pure rename). */
function headerPaths(line: string): { oldPath: string | null; path: string } {
  const rest = line.slice("diff --git ".length);
  const quoted = rest.match(/^"(.+?)" "(.+)"$/);
  if (quoted) {
    return { oldPath: stripPrefix(`"${quoted[1]}"`), path: stripPrefix(`"${quoted[2]}"`) ?? "" };
  }
  const mid = rest.indexOf(" b/");
  if (mid === -1) return { oldPath: null, path: rest };
  return { oldPath: stripPrefix(rest.slice(0, mid)), path: stripPrefix(rest.slice(mid + 1)) ?? "" };
}

export function parseUnifiedDiff(patch: string): FileDiff[] {
  const files: FileDiff[] = [];
  let file: FileDiff | null = null;
  let hunk: DiffHunk | null = null;
  let oldNo = 0;
  let newNo = 0;

  for (const line of patch.split(/\r?\n/)) {
    if (line.startsWith("diff --git ")) {
      const { oldPath, path } = headerPaths(line);
      file = { path, oldPath: oldPath === path ? null : oldPath, binary: false, hunks: [] };
      files.push(file);
      hunk = null;
      continue;
    }
    if (!file) continue;

    if (!hunk) {
      if (line.startsWith("--- ")) {
        const old = stripPrefix(line.slice(4));
        if (old !== null && old !== file.path) file.oldPath = old;
        continue;
      }
      if (line.startsWith("+++ ")) {
        const now = stripPrefix(line.slice(4));
        if (now !== null) {
          if (file.oldPath === now) file.oldPath = null;
          file.path = now;
        }
        continue;
      }
      if (line.startsWith("rename from ")) {
        file.oldPath = line.slice("rename from ".length);
        continue;
      }
      if (line.startsWith("Binary files ") || line === "GIT binary patch") {
        file.binary = true;
        continue;
      }
    }

    const h = line.match(HUNK);
    if (h) {
      oldNo = Number(h[1]);
      newNo = Number(h[2]);
      hunk = { header: line, lines: [] };
      file.hunks.push(hunk);
      continue;
    }
    if (!hunk) continue;

    if (line.startsWith("+")) {
      hunk.lines.push({ kind: "add", text: line.slice(1), oldLine: null, newLine: newNo++ });
    } else if (line.startsWith("-")) {
      hunk.lines.push({ kind: "del", text: line.slice(1), oldLine: oldNo++, newLine: null });
    } else if (line.startsWith(" ")) {
      hunk.lines.push({ kind: "context", text: line.slice(1), oldLine: oldNo++, newLine: newNo++ });
    } else if (line.startsWith("\\")) {
      hunk.lines.push({ kind: "note", text: line.slice(1).trim(), oldLine: null, newLine: null });
    }
  }
  return files;
}
