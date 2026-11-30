import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  events,
  ipc,
  type ChangesDetectedEvent,
  type RemoveWorktreeRequest,
  type StartSessionRequest,
  type StopSessionRequest,
} from "../../lib/ipc";

export const sessionKeys = {
  list: (taskId: string) => ["sessions", "list", taskId] as const,
  candidates: (taskId: string) => ["sessions", "candidates", taskId] as const,
  changeSets: (sessionId: string) => ["change-sets", sessionId] as const,
  diff: (changeSetId: string) => ["change-sets", "diff", changeSetId] as const,
  worktrees: (projectId: string) => ["worktrees", projectId] as const,
};

export function useSessions(taskId: string) {
  return useQuery({ queryKey: sessionKeys.list(taskId), queryFn: () => ipc.listSessions(taskId) });
}

/** Running agents that could be linked. Only scanned when asked: it walks every process. */
export function useCandidates(taskId: string, enabled: boolean) {
  return useQuery({
    queryKey: sessionKeys.candidates(taskId),
    queryFn: () => ipc.detectSessions(taskId),
    enabled,
    staleTime: 0,
  });
}

export function useChangeSets(sessionId: string | null) {
  return useQuery({
    queryKey: sessionKeys.changeSets(sessionId ?? ""),
    queryFn: () => ipc.listChangeSets(sessionId as string),
    enabled: sessionId !== null,
  });
}

/** A change set is immutable, so its patch never needs refetching. */
export function useDiff(changeSetId: string | null) {
  return useQuery({
    queryKey: sessionKeys.diff(changeSetId ?? ""),
    queryFn: () => ipc.changeSetDiff(changeSetId as string),
    enabled: changeSetId !== null,
    staleTime: Infinity,
  });
}

export function useTaskWorktree(projectId: string, taskId: string) {
  const query = useQuery({
    queryKey: sessionKeys.worktrees(projectId),
    queryFn: () => ipc.listWorktrees(projectId),
  });
  return { ...query, worktree: query.data?.find((w) => w.taskId === taskId) ?? null };
}

export function useStartSession() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (req: StartSessionRequest) => ipc.startSession(req),
    onSuccess: (s) => {
      void qc.invalidateQueries({ queryKey: sessionKeys.list(s.taskId) });
      void qc.invalidateQueries({ queryKey: sessionKeys.candidates(s.taskId) });
    },
  });
}

export function useStopSession() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (req: StopSessionRequest) => ipc.stopSession(req),
    onSuccess: ({ session }) => {
      void qc.invalidateQueries({ queryKey: sessionKeys.list(session.taskId) });
      void qc.invalidateQueries({ queryKey: sessionKeys.changeSets(session.id) });
    },
  });
}

export function useCapture() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (sessionId: string) => ipc.captureChanges(sessionId),
    onSuccess: (cs) => void qc.invalidateQueries({ queryKey: sessionKeys.changeSets(cs.sessionId) }),
  });
}

export function useCreateWorktree(projectId: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (taskId: string) => ipc.createWorktree(taskId),
    onSuccess: () => void qc.invalidateQueries({ queryKey: sessionKeys.worktrees(projectId) }),
  });
}

export function useRemoveWorktree(projectId: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (req: RemoveWorktreeRequest) => ipc.removeWorktree(req),
    onSuccess: () => void qc.invalidateQueries({ queryKey: sessionKeys.worktrees(projectId) }),
  });
}

/** Normalize a Windows path for comparison: separators and case. */
export function samePath(a: string, b: string): boolean {
  const norm = (p: string) => p.replace(/[\\/]+/g, "\\").replace(/\\$/, "").toLowerCase();
  return norm(a) === norm(b);
}

/**
 * Follow backend events for one task: session status changes refresh the
 * session list, and file-watcher summaries are collected per folder so the
 * screen can say "changed since the last capture". Watcher events are a hint
 * to capture, never evidence.
 */
export function useLiveTask(taskId: string) {
  const qc = useQueryClient();
  const [changes, setChanges] = useState<Record<string, ChangesDetectedEvent & { at: number }>>({});

  useEffect(() => {
    let alive = true;
    const unlisten: Array<() => void> = [];
    const keep = (fn: () => void) => (alive ? unlisten.push(fn) : fn());

    void events
      .onSessionUpdated((e) => {
        if (e.taskId !== taskId) return;
        void qc.invalidateQueries({ queryKey: sessionKeys.list(taskId) });
        void qc.invalidateQueries({ queryKey: sessionKeys.changeSets(e.sessionId) });
      })
      .then(keep, () => undefined);
    void events
      .onChangesDetected((e) => {
        setChanges((prev) => {
          const old = Object.values(prev).find((p) => samePath(p.root, e.root));
          const merged = old ? Array.from(new Set([...old.paths, ...e.paths])).sort() : e.paths;
          const total = old ? Math.max(merged.length, old.totalChanged, e.totalChanged) : e.totalChanged;
          return {
            ...prev,
            [e.root.toLowerCase()]: {
              ...e,
              paths: merged.slice(0, 200),
              totalChanged: total,
              truncated: e.truncated || (old?.truncated ?? false) || merged.length > 200,
              at: Date.now(),
            },
          };
        });
      })
      .then(keep, () => undefined);

    return () => {
      alive = false;
      unlisten.forEach((fn) => fn());
    };
  }, [qc, taskId]);

  /** Forget what was seen in a folder (after a capture there). */
  const clear = (root: string) =>
    setChanges((prev) => {
      const next = { ...prev };
      for (const key of Object.keys(next)) if (samePath(key, root)) delete next[key];
      return next;
    });

  const pendingIn = (root: string) =>
    Object.values(changes).find((c) => samePath(c.root, root)) ?? null;

  return { pendingIn, clear };
}
