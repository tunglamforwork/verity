import { errorMessage } from "../../lib/ipc";
import { useTask } from "./api";
import { TaskForm } from "./TaskForm";

/** Loads a task, then hands it to the form (which seeds its state once on mount). */
export function EditTask({ taskId }: { taskId: string }) {
  const query = useTask(taskId);

  if (query.isPending) return <p className="text-muted-foreground">Loading…</p>;
  if (query.isError) {
    return (
      <p role="alert" className="text-refuted">
        {errorMessage(query.error)}
      </p>
    );
  }
  return <TaskForm projectId={query.data.projectId} task={query.data} />;
}
