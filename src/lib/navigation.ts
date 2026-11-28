import { create } from "zustand";

/** What the main pane shows for the selected project. */
export type View =
  | { kind: "dashboard" }
  | { kind: "new-task" }
  | { kind: "task"; taskId: string }
  | { kind: "edit-task"; taskId: string };

interface Navigation {
  projectId: string | null;
  view: View;
  /** Selecting a project always returns to its dashboard. */
  selectProject: (projectId: string | null) => void;
  show: (view: View) => void;
}

/** Ephemeral UI state only; persisted data lives in SQLite behind TanStack Query. */
export const useNavigation = create<Navigation>((set) => ({
  projectId: null,
  view: { kind: "dashboard" },
  selectProject: (projectId) => set({ projectId, view: { kind: "dashboard" } }),
  show: (view) => set({ view }),
}));
