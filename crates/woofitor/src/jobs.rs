use gpui::{Context, Entity, Global, SharedString};
use std::time::Duration;

const DONE_LINGER: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobId(u64);

impl JobId {
    pub fn as_u64(self) -> u64 {
        self.0
    }
}

pub enum Progress {
    Intermediate,
    Fraction(f32),
}

pub enum JobState {
    Running(Progress),
    Done,
    Failed(SharedString),
}

pub struct Job {
    pub id: JobId,
    pub title: SharedString,
    pub state: JobState,
}

#[derive(Default)]
pub struct Jobs {
    jobs: Vec<Job>,
    next: u64,
}

pub struct GlobalJobs(pub Entity<Jobs>);

impl Global for GlobalJobs {}

impl Jobs {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self::default()
    }

    pub fn start(&mut self, title: impl Into<SharedString>, cx: &mut Context<Self>) -> JobId {
        let id = JobId(self.next);

        self.next += 1;
        self.jobs.push(Job {
            id,
            title: title.into(),
            state: JobState::Running(Progress::Intermediate),
        });

        cx.notify();
        id
    }

    pub fn update(&mut self, id: JobId, state: JobState, cx: &mut Context<Self>) {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return;
        };
        
        let done = matches!(state, JobState::Done);
        job.state = state;
        
        if done {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(DONE_LINGER).await;
                this.update(cx, |this, cx| this.dismiss(id, cx)).ok();
            })
            .detach();
        }
        
        cx.notify();
    }

    pub fn dismiss(&mut self, id: JobId, cx: &mut Context<Self>) {
        self.jobs.retain(|job| job.id != id);
        cx.notify();
    }

    pub fn running(&self) -> usize {
        self.jobs
            .iter()
            .filter(|job| matches!(job.state, JobState::Running(_)))
            .count()
    }

    pub fn jobs(&self) -> &[Job] {
        &self.jobs
    }
}
