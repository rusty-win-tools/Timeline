use super::{Review, Session, confirm, files, text};
use anyhow::{Context, Result, bail, ensure};
use rusty_timeline_engine::model::{Edit, History};
use serde_json::{Value, json};
use std::{
    io::{Error, ErrorKind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

pub(super) struct Transfer {
    cancel: Arc<AtomicBool>,
    task: Option<JoinHandle<Result<Option<Review>>>>,
}

impl Transfer {
    fn start(
        job: impl FnOnce(&AtomicBool) -> Result<Option<Review>> + Send + 'static,
    ) -> Result<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let task = thread::Builder::new()
            .name("Timeline file transfer".into())
            .spawn(move || job(&stop))?;
        Ok(Self {
            cancel,
            task: Some(task),
        })
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for Transfer {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            self.cancel();
            let _ = task.join();
        }
    }
}

impl Session {
    pub(super) fn start_transfer(&mut self, request: &Value) -> Result<Value> {
        let preview = request["op"] == "preview";
        let inputs = if preview {
            ensure!(
                self.review.is_none(),
                "Finish or cancel the current import first"
            );
            crate::input_paths(&request["paths"])?
        } else {
            confirm(request)?;
            crate::input_paths(&json!([request["path"]]))?
        };
        let [path] = inputs.as_slice() else {
            bail!("Choose one Timeline file at a time");
        };
        self.profile.require_separate_copy(path)?;
        let path = path.clone();
        let library = self.history.live.clone();
        self.transfer = Some(if preview {
            Transfer::start(move |cancel| {
                let imported = files::import(&path, cancel)?;
                let current = library.timelines.len();
                // Freeze the validated data and its collision-free names, not a link to mutable input.
                let mut candidate = History::new(library);
                candidate
                    .apply(Edit::Import(imported.timelines))
                    .map_err(anyhow::Error::msg)?;
                let timelines = candidate.live.timelines.split_off(current);
                Ok(Some(Review { path, timelines }))
            })?
        } else {
            let format = text(request, "format")?.to_owned();
            Transfer::start(move |cancel| {
                files::export(&path, &library, &format, cancel)?;
                Ok(None)
            })?
        });
        Ok(json!({"busy":true}))
    }

    pub(super) fn transfer_status(&mut self) -> Result<Value> {
        let active = self.transfer.as_mut().context("No transfer is running")?;
        if !active.task.as_ref().is_some_and(JoinHandle::is_finished) {
            return Ok(json!({"busy":true}));
        }
        let task = active.task.take().context("File worker unavailable")?;
        let stopped = active.cancel.load(Ordering::Relaxed);
        self.transfer = None;
        let result = task
            .join()
            .map_err(|_| anyhow::anyhow!("File transfer stopped. Retry the operation."))?;
        let cancelled = || json!({"busy":false, "cancelled":true});
        match result {
            Ok(Some(_)) if stopped => Ok(cancelled()),
            Ok(Some(review)) => {
                self.review = Some(review);
                self.revision += 1;
                Ok(json!({"busy":false, "result":self.state(None)}))
            }
            Ok(None) => Ok(json!({"busy":false, "result":true})),
            Err(error)
                if stopped
                    && error
                        .downcast_ref::<Error>()
                        .is_some_and(|e| e.kind() == ErrorKind::Interrupted) =>
            {
                Ok(cancelled())
            }
            Err(error) => Err(error),
        }
    }
}
