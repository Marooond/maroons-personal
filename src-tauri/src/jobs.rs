//! Background jobs (scans, diagnostics): cancellable, with progress pushed as
//! `job-progress` events and results kept in memory until replaced.

use parking_lot::{Mutex, RwLock};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum JobState {
    Running { progress: Value },
    Done { result: Value },
    Failed { error: String },
    Cancelled,
}

pub struct Job {
    pub id: String,
    pub kind: String,
    pub cancel: Arc<AtomicBool>,
    pub state: RwLock<JobState>,
    pub started: i64,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct JobEvent<'a> {
    id: &'a str,
    kind: &'a str,
    #[serde(flatten)]
    state: JobState,
}

#[derive(Default)]
pub struct Jobs {
    map: Mutex<HashMap<String, Arc<Job>>>,
    /// Large results kept server-side (e.g. full scan trees), keyed by job id.
    pub blobs: Mutex<HashMap<String, Arc<dyn std::any::Any + Send + Sync>>>,
}

impl Jobs {
    /// Starts `work` on a thread. `progress` is polled every 300 ms while it runs.
    pub fn spawn<F, P>(self: &Arc<Self>, app: AppHandle, kind: &str, progress: P, work: F) -> String
    where
        F: FnOnce(Arc<AtomicBool>) -> Result<Value, String> + Send + 'static,
        P: Fn() -> Value + Send + 'static,
    {
        let id = format!("{kind}-{:x}", rand_u64());
        let job = Arc::new(Job {
            id: id.clone(),
            kind: kind.to_string(),
            cancel: Arc::new(AtomicBool::new(false)),
            state: RwLock::new(JobState::Running { progress: Value::Null }),
            started: mp_core::now_ms(),
        });
        {
            let mut m = self.map.lock();
            // Keep only the latest few jobs of each kind.
            let mut same: Vec<_> = m.values().filter(|j| j.kind == kind).map(|j| (j.started, j.id.clone())).collect();
            same.sort();
            while same.len() >= 3 {
                let (_, old) = same.remove(0);
                m.remove(&old);
                self.blobs.lock().remove(&old);
            }
            m.insert(id.clone(), job.clone());
        }
        let done = Arc::new(AtomicBool::new(false));
        {
            let (job, app, done) = (job.clone(), app.clone(), done.clone());
            std::thread::spawn(move || {
                while !done.load(Ordering::Relaxed) {
                    let p = progress();
                    *job.state.write() = JobState::Running { progress: p.clone() };
                    let _ = app.emit("job-progress", JobEvent { id: &job.id, kind: &job.kind, state: JobState::Running { progress: p } });
                    std::thread::sleep(Duration::from_millis(300));
                }
            });
        }
        std::thread::Builder::new()
            .name(format!("job-{kind}"))
            .spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(job.cancel.clone())));
                done.store(true, Ordering::Relaxed);
                let st = match r {
                    Ok(Ok(v)) if job.cancel.load(Ordering::Relaxed) => {
                        let _ = v;
                        JobState::Cancelled
                    }
                    Ok(Ok(v)) => JobState::Done { result: v },
                    Ok(Err(e)) => JobState::Failed { error: e },
                    Err(_) => JobState::Failed { error: "the job crashed; see the log".into() },
                };
                *job.state.write() = st.clone();
                let _ = app.emit("job-progress", JobEvent { id: &job.id, kind: &job.kind, state: st });
            })
            .expect("spawn job");
        id
    }

    pub fn get(&self, id: &str) -> Option<Arc<Job>> {
        self.map.lock().get(id).cloned()
    }

    pub fn cancel(&self, id: &str) -> bool {
        match self.get(id) {
            Some(j) => {
                j.cancel.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }
}

pub fn rand_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_i64(mp_core::now_ms());
    h.finish()
}
