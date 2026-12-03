use std::{
    error::Error,
    future::{Future, poll_fn},
    io,
    net::{Ipv4Addr, SocketAddrV4},
    pin::{Pin, pin},
    task::{Context, Poll, ready},
    time::Duration,
};

use tokio::{
    sync::{oneshot, watch},
    task::JoinHandle,
    time::sleep,
};
use yetlet::{
    Host, HostGroup, ResourceGroup,
    composition::{AdmissionOutcome, HostActivity, StartStatus, WorkerCompletion},
    web::{
        App, WebError,
        extract::{Json, State},
        http::{HeaderMap, StatusCode, header::HOST},
    },
};

const STEP: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Waiting,
    Running,
    Paused,
    Closed,
    Stopping,
}

#[derive(Clone, Copy)]
struct Progress {
    mode: Mode,
    completed: u64,
}

struct WorkerHost(watch::Sender<Progress>);

impl Host for WorkerHost {
    type Error = WebError;
    type Activity = WorkerActivity;
    type Resources = ();

    fn name(&self) -> &'static str {
        "worker"
    }

    fn into_resources(self) -> ResourceGroup<Self::Activity> {
        ResourceGroup::new(WorkerActivity {
            progress: self.0,
            initialized: None,
            task: None,
            completion: None,
        })
    }
}

struct WorkerActivity {
    progress: watch::Sender<Progress>,
    initialized: Option<oneshot::Receiver<()>>,
    task: Option<JoinHandle<()>>,
    completion: Option<Result<(), WebError>>,
}

impl WorkerActivity {
    fn poll_completion(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        if let Some(task) = &mut self.task {
            let result = ready!(Pin::new(task).poll(cx));
            self.task = None;
            // A completed handle cannot be polled again. Keep its outcome for poll_join.
            self.completion = Some(result.map_err(|error| io::Error::other(error).into()));
        }
        Poll::Ready(())
    }
}

impl HostActivity for WorkerActivity {
    type Error = WebError;

    fn poll_start(&mut self, _: &mut Context<'_>) -> Poll<Result<(), WebError>> {
        let (initialized, wait) = oneshot::channel();
        self.initialized = Some(wait);
        self.task = Some(tokio::spawn(work(self.progress.clone(), initialized)));
        Poll::Ready(Ok(()))
    }

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), WebError>> {
        let wait = self.initialized.as_mut().expect("worker was started");
        let result = ready!(Pin::new(wait).poll(cx));
        self.initialized = None;
        Poll::Ready(result.map_err(|error| io::Error::new(io::ErrorKind::BrokenPipe, error).into()))
    }

    fn open_admission(&mut self) -> Result<AdmissionOutcome, WebError> {
        self.progress
            .send_modify(|progress| progress.mode = Mode::Running);
        Ok(AdmissionOutcome::Opened)
    }

    fn poll_finished(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        self.poll_completion(cx)
    }

    fn close_admission(&mut self, _: &mut Context<'_>) -> Result<(), WebError> {
        self.progress.send_if_modified(|progress| {
            if matches!(progress.mode, Mode::Waiting | Mode::Running | Mode::Paused) {
                progress.mode = Mode::Closed;
                true
            } else {
                false
            }
        });
        Ok(())
    }

    fn request_shutdown(&mut self, _: &mut Context<'_>) -> Result<(), WebError> {
        self.progress
            .send_modify(|progress| progress.mode = Mode::Stopping);
        Ok(())
    }

    fn poll_join(
        &mut self,
        cx: &mut Context<'_>,
        _: Duration,
    ) -> Result<WorkerCompletion<WebError>, WebError> {
        if self.poll_completion(cx).is_pending() {
            return Ok(WorkerCompletion::Pending);
        }
        let Some(result) = self.completion.take() else {
            return Ok(WorkerCompletion::Joined(Ok(())));
        };
        if result.is_ok() {
            println!("worker: joined");
        }
        Ok(WorkerCompletion::Joined(result))
    }
}

async fn work(progress: watch::Sender<Progress>, initialized: oneshot::Sender<()>) {
    let mut changes = progress.subscribe();
    // Readiness means the task has reached its admission gate.
    let _ = initialized.send(());
    loop {
        let mode = changes
            .wait_for(|progress| matches!(progress.mode, Mode::Running | Mode::Stopping))
            .await
            .expect("worker retains the sender")
            .mode;
        if mode == Mode::Stopping {
            return;
        }
        tokio::select! {
            () = sleep(STEP) => {
                // Check the gate under the same lock used to apply pause.
                progress.send_if_modified(|progress| {
                    if progress.mode == Mode::Running {
                        progress.completed += 1;
                        true
                    } else {
                        false
                    }
                });
            }
            _ = changes.wait_for(|progress| progress.mode != Mode::Running) => {}
        }
    }
}

async fn status(State(progress): State<watch::Sender<Progress>>) -> String {
    let Progress { mode, completed } = *progress.borrow();
    format!("{mode:?} {completed}\n")
}

async fn set_running(
    State(progress): State<watch::Sender<Progress>>,
    headers: HeaderMap,
    Json(running): Json<bool>,
) -> StatusCode {
    let mut authority = headers.get_all(HOST).iter();
    let loopback = authority
        .next()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<SocketAddrV4>().ok())
        .is_some_and(|address| *address.ip() == Ipv4Addr::LOCALHOST && address.port() != 0);
    if !loopback || authority.next().is_some() {
        return StatusCode::BAD_REQUEST;
    }

    let requested = if running { Mode::Running } else { Mode::Paused };
    let mut result = StatusCode::CONFLICT;
    progress.send_if_modified(|progress| {
        if matches!(progress.mode, Mode::Running | Mode::Paused) {
            result = StatusCode::NO_CONTENT;
            let changed = progress.mode != requested;
            progress.mode = requested;
            changed
        } else {
            false
        }
    });
    result
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let (progress, _) = watch::channel(Progress {
        mode: Mode::Waiting,
        completed: 0,
    });
    let web = App::new()
        .get("/status", status)
        .post("/worker", set_running)
        .with_state(progress.clone())
        .into_host()
        .with_address("127.0.0.1:0");
    let handle = web.handle();
    let mut hosts = HostGroup::new()
        .with_host(WorkerHost(progress))
        .with_host(web)
        .build()?;
    let stop = hosts.shutdown_handle();
    let mut drive = pin!(async {
        if poll_fn(|cx| hosts.poll_start(cx)).await == StartStatus::Running
            && let Some(address) = handle.local_addr()
        {
            println!("GET http://{address}/status");
        }
        hosts
            .run_async()
            .await
            .map_err(|error| io::Error::other(error.to_string()))
    });

    tokio::select! {
        result = &mut drive => result?,
        signal = tokio::signal::ctrl_c() => {
            stop.request_shutdown();
            drive.await?;
            signal?;
        }
    }
    println!("host group: stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::timeout;
    use yetlet::composition::JoinStatus;

    #[tokio::test]
    async fn paused_worker_resumes_and_joins_on_shutdown() {
        let (progress, mut changes) = watch::channel(Progress {
            mode: Mode::Waiting,
            completed: 0,
        });
        let mut hosts = HostGroup::new()
            .with_host(WorkerHost(progress.clone()))
            .build()
            .unwrap();
        let stop = hosts.shutdown_handle();
        let mut headers = HeaderMap::new();
        headers.insert(HOST, "127.0.0.1:7878".parse().unwrap());

        let (run, exercise) = tokio::join!(hosts.run_async(), async {
            let exercise = timeout(Duration::from_secs(5), async {
                changes
                    .wait_for(|progress| progress.completed > 0)
                    .await
                    .unwrap();

                let pause =
                    set_running(State(progress.clone()), headers.clone(), Json(false)).await;
                let paused = *progress.borrow();
                sleep(STEP * 2).await;
                let still_paused = *progress.borrow();

                let resume =
                    set_running(State(progress.clone()), headers.clone(), Json(true)).await;
                changes
                    .wait_for(|progress| progress.completed > paused.completed)
                    .await
                    .unwrap();
                let pause_again = set_running(State(progress.clone()), headers, Json(false)).await;
                (pause, paused, still_paused, resume, pause_again)
            })
            .await;
            stop.request_shutdown();
            exercise
        });

        run.unwrap();
        let (pause, paused, still_paused, resume, pause_again) = exercise.unwrap();
        assert_eq!([pause, resume, pause_again], [StatusCode::NO_CONTENT; 3]);
        assert_eq!(paused.mode, Mode::Paused);
        assert_eq!(still_paused.mode, Mode::Paused);
        assert_eq!(still_paused.completed, paused.completed);
        assert_eq!(hosts.outcomes()[0].join, JoinStatus::Succeeded);
    }
}
