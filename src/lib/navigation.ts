import { create } from "zustand";

/** Tabs of the task screen. `work` is the live execution view. */
export type TaskTab = "overview" | "work" | "verification";

/** What the main pane shows for the selected project. */
export type View =
  | { kind: "dashboard" }
  | { kind: "new-task" }
  | { kind: "task"; taskId: string; tab?: TaskTab }
  | { kind: "edit-task"; taskId: string }
  /** The project's verification profiles. */
  | { kind: "profiles" };

interface Navigation {
  projectId: string | null;
  view: View;
  /** Earlier views of the current project, most recent last. */
  history: View[];
  /** Selecting a project always returns to its dashboard and clears history. */
  selectProject: (projectId: string | null) => void;
  /** Go to a view, remembering the current one for {@link back}. */
  show: (view: View) => void;
  /** Change the current view without adding a history entry (tab switches). */
  replace: (view: View) => void;
  back: () => void;
}

const MAX_HISTORY = 50;

/** Ephemeral UI state only; persisted data lives in SQLite behind TanStack Query. */
export const useNavigation = create<Navigation>((set) => ({
  projectId: null,
  view: { kind: "dashboard" },
  history: [],
  selectProject: (projectId) => set({ projectId, view: { kind: "dashboard" }, history: [] }),
  show: (view) =>
    set((s) => ({ view, history: [...s.history, s.view].slice(-MAX_HISTORY) })),
  replace: (view) => set({ view }),
  back: () =>
    set((s) => {
      if (s.history.length > 0) {
        return { view: s.history[s.history.length - 1], history: s.history.slice(0, -1) };
      }
      // Nothing remembered: every screen's parent is the dashboard.
      return s.view.kind === "dashboard" ? s : { view: { kind: "dashboard" } };
    }),
}));
