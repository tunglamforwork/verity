/*
 * Splits pasted text (a numbered list copied from a spec, ticket, or document)
 * into one string per acceptance criterion.
 */

// "1.", "1)", "(1)", "a.", "-", "•", "*" and similar list markers, plus the space after.
const MARKER = /^\s*(?:\(?\d{1,3}[.)]|\(?[a-zA-Z][.)]|[-–—•*·▪●○])\s+/;

/**
 * Returns the criteria found in `text`, with list markers removed.
 *
 * - When any line starts with a list marker, a line without one is a wrapped
 *   continuation of the previous item (as when copying from a narrow page).
 * - Otherwise every non-blank line is its own item.
 */
export function splitCriteria(text: string): string[] {
  const lines = text
    .replace(/\r\n?/g, "\n")
    .split("\n")
    .map((l) => l.replace(/\s+/g, " ").trim())
    .filter((l) => l !== "");

  const marked = lines.some((l) => MARKER.test(l));
  if (!marked) return lines;

  const items: string[] = [];
  for (const line of lines) {
    if (MARKER.test(line)) {
      items.push(line.replace(MARKER, "").trim());
    } else if (items.length > 0) {
      items[items.length - 1] = `${items[items.length - 1]} ${line}`;
    } else {
      items.push(line);
    }
  }
  return items.filter((i) => i !== "");
}
