import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ipc, type TaskDto } from "../../lib/ipc";

export const taskKeys = {
  list: (projectId: string) => ["tasks", "list", projectId] as const,
  detail: (taskId: string) => ["tasks", "detail", taskId] as const,
};

export function useTasks(projectId: string) {
  return useQuery({
    queryKey: taskKeys.list(projectId),
    queryFn: () => ipc.listTasks(projectId),
  });
}

export function useTask(taskId: string) {
  return useQuery({
    queryKey: taskKeys.detail(taskId),
    queryFn: () => ipc.getTask(taskId),
  });
}

/**
 * Wrap a task-returning command: on success, store the fresh task and refresh
 * the project's list (ordering and counts depend on `updatedAt` and status).
 */
function useTaskMutation<TVars>(command: (vars: TVars) => Promise<TaskDto>) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: command,
    onSuccess: (task) => {
      queryClient.setQueryData(taskKeys.detail(task.id), task);
      void queryClient.invalidateQueries({ queryKey: taskKeys.list(task.projectId) });
    },
  });
}

export const useCreateTask = () => useTaskMutation(ipc.createTask);
export const useUpdateTask = () => useTaskMutation(ipc.updateTask);
export const useStartTask = () => useTaskMutation(ipc.startTask);
export const useCompleteTask = () => useTaskMutation(ipc.completeTask);
export const useArchiveTask = () => useTaskMutation(ipc.archiveTask);
