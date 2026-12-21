//! Background job runner. Jobs run on their own thread and send back a
//! closure that is applied to the application state on the UI thread.

use crate::app::FalconApp;
use crossbeam_channel::{unbounded, Receiver, Sender};
use std::sync::atomic::{AtomicU64, Ordering};

// a panic in a job is caught below: with `panic = "abort"` it would close the application
#[cfg(panic = "abort")]
compile_error!("background jobs rely on unwinding: do not set panic = \"abort\"");

pub type Apply = Box<dyn FnOnce(&mut FalconApp) + Send>;

pub enum Msg {
    Apply(Apply),
    Progress { tab: u64, job: u64, text: String },
    FsEvent { tab: u64, git_dir: bool },
}

#[derive(Clone)]
pub struct Jobs {
    tx: Sender<Msg>,
    ctx: egui::Context,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone)]
pub struct JobCtx {
    tx: Sender<Msg>,
    ctx: egui::Context,
    pub tab: u64,
    pub job: u64,
}

impl JobCtx {
    pub fn progress(&self, text: impl Into<String>) {
        let _ = self.tx.send(Msg::Progress { tab: self.tab, job: self.job, text: text.into() });
        self.ctx.request_repaint();
    }
}

impl Jobs {
    pub fn new(ctx: egui::Context) -> (Self, Receiver<Msg>) {
        let (tx, rx) = unbounded();
        (Self { tx, ctx }, rx)
    }

    pub fn sender(&self) -> Sender<Msg> {
        self.tx.clone()
    }

    pub fn ctx(&self) -> &egui::Context {
        &self.ctx
    }

    /// Spawns a job; returns its id.
    pub fn spawn(&self, tab: u64, f: impl FnOnce(&JobCtx) -> Apply + Send + 'static) -> u64 {
        let job = next_id();
        let jc = JobCtx { tx: self.tx.clone(), ctx: self.ctx.clone(), tab, job };
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::Builder::new()
            .name(format!("job-{job}"))
            .spawn(move || {
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&jc)));
                let apply: Apply = match res {
                    Ok(a) => a,
                    Err(e) => {
                        let msg = e
                            .downcast_ref::<String>()
                            .cloned()
                            .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                            .unwrap_or_else(|| "unknown panic".into());
                        Box::new(move |app: &mut FalconApp| {
                            app.finish_job(tab, job);
                            app.toasts.error(format!("Internal error: {msg}"));
                        })
                    }
                };
                let _ = tx.send(Msg::Apply(apply));
                ctx.request_repaint();
            })
            .expect("spawn thread");
        job
    }
}
