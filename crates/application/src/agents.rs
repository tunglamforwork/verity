use uuid::Uuid;
use verity_agents::{DetectedSession, SessionDetector};
use verity_domain::{AgentSession, AgentType, AttributionConfidence, SessionOrigin, SessionStatus};
use verity_git::GitInspector;

use crate::error::{ApplicationError, ApplicationResult};
use crate::sessions::SessionService;

/// A running agent session that could be linked to a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionCandidate {
    pub detected: DetectedSession,
    /// What linking it would record: `High` in the task's worktree.
    pub attribution: AttributionConfidence,
}

/// Linking running coding agents to tasks, and noticing when they exit.
///
/// Builds on [`SessionService`]: every session still has to work in the
/// task's repository or the task's worktree. A process id is only ever taken
/// from Verity's own scan; the UI can name a detected session by its pid,
/// but the pid is looked up again here rather than trusted.
#[derive(Debug, Clone)]
pub struct AgentService<G, D> {
    sessions: SessionService<G>,
    detector: D,
}

/// Outcome of stopping a session: the final change set is captured when the
/// session ends, but a failed capture does not undo the stop.
#[derive(Debug)]
pub struct StoppedSession {
    pub session: AgentSession,
    pub final_capture: ApplicationResult<verity_domain::ChangeSet>,
}

impl<G: GitInspector, D: SessionDetector> AgentService<G, D> {
    pub fn new(sessions: SessionService<G>, detector: D) -> Self {
        Self { sessions, detector }
    }

    /// Running agent sessions working in the task's repository or its
    /// worktree that are not already linked to a running session.
    pub async fn detect(&self, task_id: Uuid) -> ApplicationResult<Vec<SessionCandidate>> {
        let task = self.sessions.task(task_id).await?;
        let linked = self.sessions.running().await?;
        let mut candidates = Vec::new();
        for detected in self.detector.detect().await {
            if is_linked(&linked, &detected) {
                continue;
            }
            // Not this task's folder (or unreadable): not a candidate.
            if let Ok(place) = self
                .sessions
                .locate(&task, &detected.working_directory)
                .await
            {
                candidates.push(SessionCandidate {
                    detected,
                    attribution: AttributionConfidence::for_location(place.in_task_worktree),
                });
            }
        }
        Ok(candidates)
    }

    /// Link the running `agent_type` process `pid` to the task. The process
    /// is found again by Verity's own scan; its working directory and session
    /// id come from there.
    pub async fn link(
        &self,
        task_id: Uuid,
        agent_type: AgentType,
        pid: u32,
    ) -> ApplicationResult<AgentSession> {
        let detected = self
            .detector
            .detect()
            .await
            .into_iter()
            .find(|d| d.agent_type == agent_type && d.pid == pid)
            .ok_or(ApplicationError::AgentNotDetected { agent_type, pid })?;
        if let Some(existing) = self
            .sessions
            .running()
            .await?
            .into_iter()
            .find(|s| same_process(s, &detected))
        {
            return Err(ApplicationError::AlreadyLinked(existing.id));
        }
        self.sessions
            .open(
                task_id,
                agent_type,
                &detected.working_directory,
                detected.external_id,
                SessionOrigin::Detected { pid },
            )
            .await
    }

    /// End a running session and capture its final change set.
    pub async fn stop(
        &self,
        session_id: Uuid,
        status: SessionStatus,
    ) -> ApplicationResult<StoppedSession> {
        let session = self.sessions.finish(session_id, status).await?;
        let final_capture = self.sessions.capture_changes(session_id).await;
        Ok(StoppedSession {
            session,
            final_capture,
        })
    }

    /// Mark detected sessions whose agent process has exited as `Completed`
    /// (the agent ended; this says nothing about whether its work is right)
    /// and capture their final change sets. Returns what changed.
    pub async fn reconcile(&self) -> ApplicationResult<Vec<StoppedSession>> {
        let running: Vec<AgentSession> = self
            .sessions
            .running()
            .await?
            .into_iter()
            .filter(|s| matches!(s.origin, SessionOrigin::Detected { .. }))
            .collect();
        if running.is_empty() {
            return Ok(vec![]);
        }
        let alive = self.detector.detect().await;
        let mut ended = Vec::new();
        for session in running {
            if alive.iter().any(|d| same_process(&session, d)) {
                continue;
            }
            match self.stop(session.id, SessionStatus::Completed).await {
                Ok(stopped) => ended.push(stopped),
                // Stopped by the user in the meantime.
                Err(ApplicationError::Domain(_)) => {}
                Err(err) => return Err(err),
            }
        }
        Ok(ended)
    }
}

fn same_process(session: &AgentSession, detected: &DetectedSession) -> bool {
    session.agent_type == detected.agent_type && session.origin.pid() == Some(detected.pid)
}

fn is_linked(running: &[AgentSession], detected: &DetectedSession) -> bool {
    running.iter().any(|s| same_process(s, detected))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use verity_domain::DomainError;
    use verity_git::{GitCli, same_path};

    use super::*;
    use crate::sessions::tests::{Fixture, active_task, fixture, new_repo};

    /// A detector that reports whatever the test puts in it.
    #[derive(Clone, Default)]
    struct FakeDetector(Arc<Mutex<Vec<DetectedSession>>>);

    impl FakeDetector {
        fn set(&self, sessions: Vec<DetectedSession>) {
            *self.0.lock().unwrap() = sessions;
        }
    }

    impl SessionDetector for FakeDetector {
        async fn detect(&self) -> Vec<DetectedSession> {
            self.0.lock().unwrap().clone()
        }
    }

    fn detected(agent_type: AgentType, pid: u32, dir: PathBuf) -> DetectedSession {
        DetectedSession {
            agent_type,
            pid,
            working_directory: dir,
            external_id: Some(format!("ext-{pid}")),
            started_at: None,
        }
    }

    fn service(f: &Fixture) -> (AgentService<GitCli, FakeDetector>, FakeDetector) {
        let detector = FakeDetector::default();
        (
            AgentService::new(f.sessions.clone(), detector.clone()),
            detector,
        )
    }

    #[tokio::test]
    async fn detect_lists_only_sessions_in_the_tasks_folders_with_their_attribution() {
        let f = fixture().await;
        let task = active_task(&f).await;
        let wt = f.worktrees.create(task.id).await.unwrap();
        let other_dir = tempfile::tempdir().unwrap();
        let other = new_repo(other_dir.path(), "other");
        let (agents, detector) = service(&f);
        detector.set(vec![
            detected(AgentType::ClaudeCode, 1, wt.path.clone()),
            detected(AgentType::OpenCode, 2, f.root.join(".")),
            detected(AgentType::ClaudeCode, 3, other),
            detected(AgentType::OpenCode, 4, f.root.join("missing-folder")),
        ]);

        let found = agents.detect(task.id).await.unwrap();

        let by_pid = |pid| found.iter().find(|c| c.detected.pid == pid);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(by_pid(1).unwrap().attribution, AttributionConfidence::High);
        assert_eq!(by_pid(2).unwrap().attribution, AttributionConfidence::Low);
    }

    #[tokio::test]
    async fn link_uses_the_backends_own_scan_and_only_once() {
        let f = fixture().await;
        let task = active_task(&f).await;
        let wt = f.worktrees.create(task.id).await.unwrap();
        let (agents, detector) = service(&f);
        detector.set(vec![detected(AgentType::ClaudeCode, 7, wt.path.clone())]);

        let session = agents
            .link(task.id, AgentType::ClaudeCode, 7)
            .await
            .unwrap();
        assert_eq!(session.origin, SessionOrigin::Detected { pid: 7 });
        assert_eq!(session.external_id.as_deref(), Some("ext-7"));
        assert_eq!(session.attribution, AttributionConfidence::High);
        assert!(same_path(&session.working_directory, &wt.path));

        assert!(matches!(
            agents.link(task.id, AgentType::ClaudeCode, 7).await.unwrap_err(),
            ApplicationError::AlreadyLinked(id) if id == session.id
        ));
        assert!(agents.detect(task.id).await.unwrap().is_empty());
        // A pid the scan did not report is refused, whatever the UI claims.
        assert!(matches!(
            agents
                .link(task.id, AgentType::ClaudeCode, 8)
                .await
                .unwrap_err(),
            ApplicationError::AgentNotDetected { pid: 8, .. }
        ));
        assert!(matches!(
            agents
                .link(task.id, AgentType::OpenCode, 7)
                .await
                .unwrap_err(),
            ApplicationError::AgentNotDetected { .. }
        ));
    }

    #[tokio::test]
    async fn link_still_requires_the_tasks_folder() {
        let f = fixture().await;
        let task = active_task(&f).await;
        let other_dir = tempfile::tempdir().unwrap();
        let other = new_repo(other_dir.path(), "other");
        let (agents, detector) = service(&f);
        detector.set(vec![detected(AgentType::OpenCode, 9, other)]);

        assert!(matches!(
            agents
                .link(task.id, AgentType::OpenCode, 9)
                .await
                .unwrap_err(),
            ApplicationError::OutsideProject(_)
        ));
    }

    #[tokio::test]
    async fn stop_captures_the_final_change_set() {
        let f = fixture().await;
        let task = active_task(&f).await;
        let (agents, _detector) = service(&f);
        let session = f
            .sessions
            .start(task.id, AgentType::Other, &f.root, None)
            .await
            .unwrap();
        fs::write(f.root.join("agent.txt"), "x\n").unwrap();

        let stopped = agents
            .stop(session.id, SessionStatus::Failed)
            .await
            .unwrap();

        assert_eq!(stopped.session.status, SessionStatus::Failed);
        let cs = stopped.final_capture.unwrap();
        assert_eq!(cs.files[0].path, "agent.txt");
        assert!(matches!(
            agents
                .stop(session.id, SessionStatus::Completed)
                .await
                .unwrap_err(),
            ApplicationError::Domain(DomainError::InvalidSessionTransition { .. })
        ));
    }

    #[tokio::test]
    async fn reconcile_completes_detected_sessions_whose_process_exited() {
        let f = fixture().await;
        let task = active_task(&f).await;
        let (agents, detector) = service(&f);
        detector.set(vec![
            detected(AgentType::ClaudeCode, 1, f.root.clone()),
            detected(AgentType::OpenCode, 2, f.root.clone()),
        ]);
        let gone = agents
            .link(task.id, AgentType::ClaudeCode, 1)
            .await
            .unwrap();
        let alive = agents.link(task.id, AgentType::OpenCode, 2).await.unwrap();
        let manual = f
            .sessions
            .start(task.id, AgentType::Other, &f.root, None)
            .await
            .unwrap();

        // Process 1 exits; so does nothing a manual session could depend on.
        detector.set(vec![detected(AgentType::OpenCode, 2, f.root.clone())]);
        let ended = agents.reconcile().await.unwrap();

        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].session.id, gone.id);
        assert_eq!(ended[0].session.status, SessionStatus::Completed);
        assert!(ended[0].final_capture.is_ok());
        for id in [alive.id, manual.id] {
            assert_eq!(
                f.sessions.get(id).await.unwrap().status,
                SessionStatus::Running
            );
        }
        assert!(agents.reconcile().await.unwrap().is_empty());
    }
}
