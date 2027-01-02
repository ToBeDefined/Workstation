use std::future::Future;
use std::pin::Pin;

pub type BackgroundJob = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

pub trait BackgroundJobPort: Send + Sync {
    fn spawn(&self, name: &'static str, job: BackgroundJob);
}

#[derive(Debug, Clone)]
pub struct EventsHistoryQuery {
    pub task_id: Option<String>,
    pub thread_id: Option<String>,
    pub after_seq: i64,
    pub before_seq: Option<i64>,
    pub tail: bool,
    pub limit: i64,
}
