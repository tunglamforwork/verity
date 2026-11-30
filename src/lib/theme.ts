/**
 * Follow the Windows light/dark setting, live. The `dark` class drives both
 * the CSS tokens in `App.css` and shadcn's `dark:` variants.
 */
export function followSystemTheme(root: HTMLElement = document.documentElement): () => void {
  const query = window.matchMedia?.("(prefers-color-scheme: dark)");
  const apply = () => root.classList.toggle("dark", query ? query.matches : true);
  apply();
  query?.addEventListener("change", apply);
  return () => query?.removeEventListener("change", apply);
}
