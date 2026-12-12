// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::HashMap,
    sync::{
        Arc, Weak,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread::{self, JoinHandle},
};

use augustus_eu4::content::ContentStack;

struct Request {
    stack: Arc<ContentStack>,
    layer: String,
    relative: String,
}

struct Job {
    view: i64,
    _request: Arc<Request>,
    result: Receiver<Vec<u8>>,
}

type Work = (Weak<Request>, Sender<Vec<u8>>);

#[derive(Default)]
pub(super) struct Reader {
    next_id: i64,
    jobs: HashMap<i64, Job>,
    worker: Option<(Sender<Work>, JoinHandle<()>)>,
}

impl Reader {
    pub fn request(
        &mut self,
        view: i64,
        stack: Arc<ContentStack>,
        layer: String,
        relative: String,
    ) -> i64 {
        let (queue, _) = self.worker.get_or_insert_with(|| {
            let (queue, work) = mpsc::channel::<Work>();
            let handle = thread::spawn(move || {
                for (request, result) in work {
                    // Removing the job releases queued requests and their content stacks.
                    let Some(request) = request.upgrade() else {
                        continue;
                    };
                    let preferred = (!request.layer.is_empty()).then_some(request.layer.as_str());
                    let bytes = request
                        .stack
                        .read_in_layer_or_stack(preferred, &request.relative)
                        .map(|asset| asset.bytes)
                        .unwrap_or_default();
                    let _ = result.send(bytes);
                }
            });
            (queue, handle)
        });
        let request = Arc::new(Request {
            stack,
            layer,
            relative,
        });
        let (send, result) = mpsc::channel();
        let _ = queue.send((Arc::downgrade(&request), send));
        self.next_id += 1;
        self.jobs.insert(
            self.next_id,
            Job {
                view,
                _request: request,
                result,
            },
        );
        self.next_id
    }

    pub fn poll(&mut self, id: i64) -> Option<Vec<u8>> {
        let Some(job) = self.jobs.get(&id) else {
            return Some(Vec::new());
        };
        let bytes = match job.result.try_recv() {
            Ok(bytes) => bytes,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Vec::new(),
        };
        self.jobs.remove(&id);
        Some(bytes)
    }

    pub fn wait(&mut self, id: i64) -> Vec<u8> {
        self.jobs
            .remove(&id)
            .and_then(|job| job.result.recv().ok())
            .unwrap_or_default()
    }

    pub fn retain_views(&mut self, keep: impl Fn(i64) -> bool) {
        self.jobs.retain(|_, job| keep(job.view));
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.jobs.clear();
        if let Some((queue, handle)) = self.worker.take() {
            drop(queue);
            let _ = handle.join();
        }
    }
}
