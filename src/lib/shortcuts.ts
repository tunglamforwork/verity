import { useEffect } from "react";
import { useNavigation } from "./navigation";

/** Focus is in a field that owns its own keys. */
function isEditable(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName);
}

/** A modal (dialog, menu) is open and handles Escape itself. */
function modalOpen(): boolean {
  return document.querySelector('[role="dialog"], [role="alertdialog"], [role="menu"]') !== null;
}

/**
 * Window-wide shortcuts, the way a Windows app behaves:
 * - Ctrl+N: new task in the selected project
 * - Alt+Left or the mouse Back button: go back
 * - Escape on a form: cancel it
 * - Browser-only keys (reload, find, print) do nothing in the packaged app
 */
export function useGlobalShortcuts(hasProject: boolean) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const nav = useNavigation.getState();
      if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "n") {
        e.preventDefault();
        if (hasProject && nav.view.kind !== "new-task") nav.show({ kind: "new-task" });
        return;
      }
      if (e.altKey && e.key === "ArrowLeft") {
        e.preventDefault();
        nav.back();
        return;
      }
      if (e.key === "Escape" && !modalOpen()) {
        // Escape cancels a form, like a dialog's Cancel button.
        if (nav.view.kind === "new-task" || nav.view.kind === "edit-task") nav.back();
        return;
      }
      if (import.meta.env.PROD && e.ctrlKey && ["r", "f", "p", "g"].includes(e.key.toLowerCase())) {
        e.preventDefault();
      }
      if (import.meta.env.PROD && e.key === "F5") e.preventDefault();
    };
    // Mouse "Back" button (button 3), as in Explorer.
    const onMouse = (e: MouseEvent) => {
      if (e.button === 3) {
        e.preventDefault();
        useNavigation.getState().back();
      }
    };
    // The browser's context menu (Reload, Inspect) is not part of the app; keep it for text.
    const onContext = (e: MouseEvent) => {
      if (!import.meta.env.PROD) return;
      const target = e.target as HTMLElement | null;
      if (isEditable(target) || target?.closest(".selectable, pre, code")) return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("mouseup", onMouse);
    window.addEventListener("contextmenu", onContext);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("mouseup", onMouse);
      window.removeEventListener("contextmenu", onContext);
    };
  }, [hasProject]);
}
