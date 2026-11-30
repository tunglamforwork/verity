import { describe, expect, it } from "vitest";
import { parseUnifiedDiff } from "./diff";

const PATCH = [
  "diff --git a/src/auth.rs b/src/login.rs",
  "similarity index 80%",
  "rename from src/auth.rs",
  "rename to src/login.rs",
  "index 1111111..2222222 100644",
  "--- a/src/auth.rs",
  "+++ b/src/login.rs",
  "@@ -1,3 +1,4 @@",
  " fn main() {",
  "-    old();",
  "+    new();",
  "+    more();",
  " }",
  "\\ No newline at end of file",
  "diff --git a/assets/logo.png b/assets/logo.png",
  "new file mode 100644",
  "index 0000000..3333333",
  "Binary files /dev/null and b/assets/logo.png differ",
  "diff --git a/gone.txt b/gone.txt",
  "deleted file mode 100644",
  "--- a/gone.txt",
  "+++ /dev/null",
  "@@ -5,1 +0,0 @@",
  "-bye",
  "",
].join("\n");

describe("parseUnifiedDiff", () => {
  const files = parseUnifiedDiff(PATCH);

  it("splits the patch into one entry per file", () => {
    expect(files.map((f) => f.path)).toEqual(["src/login.rs", "assets/logo.png", "gone.txt"]);
  });

  it("keeps the old path of a rename", () => {
    expect(files[0].oldPath).toBe("src/auth.rs");
    expect(files[1].oldPath).toBeNull();
  });

  it("numbers lines on both sides", () => {
    const lines = files[0].hunks[0].lines;
    expect(lines.map((l) => [l.kind, l.oldLine, l.newLine])).toEqual([
      ["context", 1, 1],
      ["del", 2, null],
      ["add", null, 2],
      ["add", null, 3],
      ["context", 3, 4],
      ["note", null, null],
    ]);
  });

  it("marks binary files and gives them no hunks", () => {
    expect(files[1]).toMatchObject({ binary: true, hunks: [] });
  });

  it("names a deleted file by its old path", () => {
    expect(files[2].path).toBe("gone.txt");
    expect(files[2].hunks[0].lines[0]).toMatchObject({ kind: "del", oldLine: 5 });
  });

  it("decodes Git's quoted non-ASCII paths", () => {
    const [f] = parseUnifiedDiff(
      String.raw`diff --git "a/na\303\257ve.rs" "b/na\303\257ve.rs"
--- "a/na\303\257ve.rs"
+++ "b/na\303\257ve.rs"
@@ -0,0 +1 @@
+x
`,
    );
    expect(f.path).toBe("naïve.rs");
    expect(f.oldPath).toBeNull();
  });

  it("handles CRLF patches and an empty patch", () => {
    expect(parseUnifiedDiff(PATCH.replace(/\n/g, "\r\n"))[0].hunks[0].lines).toHaveLength(6);
    expect(parseUnifiedDiff("")).toEqual([]);
  });
});
