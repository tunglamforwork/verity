import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  events,
  ipc,
  type ApproveProfileRequest,
  type CreateProfileRequest,
  type OutputStream,
  type ReviewCriterionRequest,
  type RunDto,
  type SetCriterionChecksRequest,
  type StartVerificationRequest,
  type UpdateProfileRequest,
} from "../../lib/ipc";

export const verificationKeys = {
  profiles: (projectId: string) => ["profiles", projectId] as const,
  runs: (taskId: string) => ["runs", "list", taskId] as const,
  run: (runId: string) => ["runs", "detail", runId] as const,
  criterionChecks: (taskId: string) => ["criterion-checks", taskId] as const,
  evaluations: ["evaluations"] as const,
  evaluation: (runId: string) => ["evaluations", runId] as const,
};

export function useProfiles(projectId: string) {
  return useQuery({
    queryKey: verificationKeys.profiles(projectId),
    queryFn: () => ipc.listProfiles(projectId),
  });
}

function useProfileMutation<TVars>(projectId: string, command: (vars: TVars) => Promise<unknown>) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: command,
    onSettled: () => void qc.invalidateQueries({ queryKey: verificationKeys.profiles(projectId) }),
  });
}

export const useCreateProfile = (projectId: string) =>
  useProfileMutation(projectId, (req: CreateProfileRequest) => ipc.createProfile(req));
export const useUpdateProfile = (projectId: string) =>
  useProfileMutation(projectId, (req: UpdateProfileRequest) => ipc.updateProfile(req));
export const useDeleteProfile = (projectId: string) =>
  useProfileMutation(projectId, (profileId: string) => ipc.deleteProfile(profileId));
/** Invalidates on failure too: `approval_outdated` means the shown commands are stale. */
export const useApproveProfile = (projectId: string) =>
  useProfileMutation(projectId, (req: ApproveProfileRequest) => ipc.approveProfile(req));

export function useSuggestProfile() {
  return useMutation({ mutationFn: (projectId: string) => ipc.suggestProfile(projectId) });
}

export function useRuns(taskId: string) {
  return useQuery({ queryKey: verificationKeys.runs(taskId), queryFn: () => ipc.listVerifications(taskId) });
}

export function useRun(runId: string | null) {
  return useQuery({
    queryKey: verificationKeys.run(runId ?? ""),
    queryFn: () => ipc.getVerification(runId as string),
    enabled: runId !== null,
  });
}

export function useStartVerification() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (req: StartVerificationRequest) => ipc.startVerification(req),
    onSuccess: (_res, req) => void qc.invalidateQueries({ queryKey: verificationKeys.runs(req.taskId) }),
  });
}

export function useCancelVerification() {
  return useMutation({ mutationFn: (runId: string) => ipc.cancelVerification(runId) });
}

export const isActive = (run: Pick<RunDto, "status">) => run.status === "queued" || run.status === "running";

/** Live output of one check, as streamed since this screen started listening. */
export interface LiveLog {
  chunks: { stream: OutputStream; text: string }[];
  bytes: number;
}

/** Keep the live pane bounded even if the backend's own cap changes. */
const LIVE_LIMIT = 4 * 1024 * 1024;

/**
 * Follow a task's runs. Persisted state comes from `verification_list` and
 * `verification_get` (so a reloaded screen reconnects to a run in
 * progress); every event refreshes those queries, and `verification:log`
 * chunks are collected per check for the live pane.
 */
export function useLiveRuns(taskId: string) {
  const qc = useQueryClient();
  const [logs, setLogs] = useState<Record<string, LiveLog>>({});
  const [progress, setProgress] = useState<Record<string, { step: string; completed: number; total: number }>>({});

  useEffect(() => {
    let alive = true;
    const unlisten: Array<() => void> = [];
    const keep = (fn: () => void) => (alive ? unlisten.push(fn) : fn());
    const refresh = (runId: string) => {
      void qc.invalidateQueries({ queryKey: verificationKeys.run(runId) });
      void qc.invalidateQueries({ queryKey: verificationKeys.runs(taskId) });
      void qc.invalidateQueries({ queryKey: verificationKeys.evaluation(runId) });
    };

    void events.onVerificationStarted((e) => e.taskId === taskId && refresh(e.verificationRunId)).then(keep, () => undefined);
    void events.onCheckStarted((e) => refresh(e.verificationRunId)).then(keep, () => undefined);
    void events.onCheckCompleted((e) => refresh(e.verificationRunId)).then(keep, () => undefined);
    void events
      .onVerificationCompleted((e) => e.taskId === taskId && refresh(e.verificationRunId))
      .then(keep, () => undefined);
    void events.onVerificationFailed((e) => e.taskId === taskId && refresh(e.verificationRunId)).then(keep, () => undefined);
    void events
      .onVerificationProgress((e) =>
        setProgress((p) => ({
          ...p,
          [e.verificationRunId]: { step: e.currentStep, completed: e.completedSteps, total: e.totalSteps },
        })),
      )
      .then(keep, () => undefined);
    void events
      .onVerificationLog((e) =>
        setLogs((prev) => {
          const next = { ...prev };
          for (const c of e.chunks) {
            const log = next[c.checkId] ?? { chunks: [], bytes: 0 };
            if (log.bytes >= LIVE_LIMIT) continue;
            const last = log.chunks[log.chunks.length - 1];
            const chunks =
              last && last.stream === c.stream
                ? [...log.chunks.slice(0, -1), { stream: c.stream, text: last.text + c.text }]
                : [...log.chunks, { stream: c.stream, text: c.text }];
            next[c.checkId] = { chunks, bytes: log.bytes + c.text.length };
          }
          return next;
        }),
      )
      .then(keep, () => undefined);

    return () => {
      alive = false;
      unlisten.forEach((fn) => fn());
    };
  }, [qc, taskId]);

  return { logs, progress };
}

/** The checks mapped to each of the task's criteria. */
export function useCriterionChecks(taskId: string) {
  return useQuery({
    queryKey: verificationKeys.criterionChecks(taskId),
    queryFn: () => ipc.listCriterionChecks(taskId),
  });
}

/** Replacing a mapping changes every run's evaluation of that criterion. */
export function useSetCriterionChecks(taskId: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (req: SetCriterionChecksRequest) => ipc.setCriterionChecks(req),
    onSettled: () => {
      void qc.invalidateQueries({ queryKey: verificationKeys.criterionChecks(taskId) });
      void qc.invalidateQueries({ queryKey: verificationKeys.evaluations });
    },
  });
}

/** A finished run's criteria and verdict; `null` while the run is still going. */
export function useEvaluation(run: Pick<RunDto, "id" | "status"> | null) {
  return useQuery({
    queryKey: verificationKeys.evaluation(run?.id ?? ""),
    queryFn: () => ipc.evaluateVerification(run?.id as string),
    enabled: run !== null && !isActive(run),
  });
}

export function useReviewCriterion() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (req: ReviewCriterionRequest) => ipc.reviewCriterion(req),
    onSuccess: (_res, req) => void qc.invalidateQueries({ queryKey: verificationKeys.evaluation(req.runId) }),
  });
}
