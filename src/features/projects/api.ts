import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { open } from "@tauri-apps/plugin-dialog";
import { ipc } from "../../lib/ipc";

export const projectKeys = {
  all: ["projects"] as const,
  detail: (id: string) => ["projects", id] as const,
};

export function useProjects() {
  return useQuery({ queryKey: projectKeys.all, queryFn: ipc.listProjects });
}

export function useProjectDetails(id: string | null) {
  return useQuery({
    queryKey: projectKeys.detail(id ?? ""),
    queryFn: () => ipc.getProject(id as string),
    enabled: id !== null,
    // Git state changes outside the app; re-check when the window regains focus.
    refetchOnWindowFocus: true,
  });
}

/** Ask the user for a folder, then register the repository containing it. */
export function useAddProject() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async () => {
      const path = await open({
        directory: true,
        multiple: false,
        title: "Select a Git repository",
      });
      if (path === null) return null; // dialog cancelled
      return ipc.createProject({ path });
    },
    onSuccess: (project) => {
      if (project) {
        void queryClient.invalidateQueries({ queryKey: projectKeys.all });
      }
    },
  });
}
