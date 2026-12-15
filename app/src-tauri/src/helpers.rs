//! The helper processes: one that answers searches (kept while searches come), and jobs that run to their end and
//! report as they go (indexing, the model download, the speed check).

use crate::native::Job;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// `effodio-helper.exe` beside the app.
pub fn helper_path() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let folder = exe.parent().ok_or_else(|| anyhow!("the app has no folder"))?;
    let name = format!("effodio-helper{}", std::env::consts::EXE_SUFFIX);
    let beside = folder.join(&name);
    if beside.exists() {
        return Ok(beside);
    }
    bail!("{name} is missing from {}", folder.display())
}

fn command(arguments: &[&str]) -> Result<Command> {
    let mut command = Command::new(helper_path()?);
    command.args(arguments);
    // With Windows Hello on, the person was asked once, here; the helper is handed the key on its input rather than ask
    // again (`give_key` writes it after the start).
    if handing_key() {
        command.arg(effodio_core::vault::HANDOFF_FLAG);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // no console window
    }
    Ok(command)
}

fn handing_key() -> bool {
    effodio_core::vault::hello_on(&effodio_core::vault::key_file()) && effodio_core::vault::current().is_some()
}

/// The first line a helper started with the hand-over flag reads: the key.
fn give_key(stdin: &mut Option<ChildStdin>) {
    if let (Some(input), Some(key)) = (stdin.as_mut(), effodio_core::vault::current()) {
        let _ = input.write_all(key.handoff_line().as_bytes());
        let _ = input.flush();
    }
}

/// Requests waiting for their answer, each with the helper (by its number) it was sent to.
type Waiting = Arc<Mutex<HashMap<u64, (u64, mpsc::Sender<Value>)>>>;

struct Running {
    child: Child,
    stdin: ChildStdin,
    /// Which helper this is: each start gets the next number.
    generation: u64,
}

/// Hands each answer from one helper to the request waiting for it. When that helper is gone, the requests sent to
/// it get an answer at once rather than a timeout; requests already sent to the helper started after it don't.
fn read_answers(output: impl BufRead, waiting: &Waiting, generation: u64) {
    for line in output.lines() {
        let Ok(line) = line else { break };
        let Ok(value) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(id) = value["id"].as_u64() {
            if let Some((_, sender)) = waiting.lock().unwrap().remove(&id) {
                let _ = sender.send(value);
            }
        }
    }
    waiting.lock().unwrap().retain(|_, (sent_to, sender)| {
        if *sent_to != generation {
            return true;
        }
        let _ = sender.send(json!({"ok": false, "error": "the search helper stopped"}));
        false
    });
}

/// The search helper. It quits by itself after ten idle minutes; the next request starts it again.
pub struct Serve {
    running: Mutex<Option<Running>>,
    waiting: Waiting,
    next: AtomicU64,
    started: AtomicU64,
    job: Arc<Option<Job>>,
}

impl Serve {
    pub fn new(job: Arc<Option<Job>>) -> Serve {
        Serve {
            running: Mutex::new(None),
            waiting: Arc::default(),
            next: AtomicU64::new(1),
            started: AtomicU64::new(0),
            job,
        }
    }

    fn start(&self) -> Result<Running> {
        let mut child = command(&["serve"])?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| anyhow!("can't start the search helper: {error}"))?;
        if let Some(job) = self.job.as_ref() {
            job.add(&child);
        }
        let mut stdin = child.stdin.take();
        if handing_key() {
            give_key(&mut stdin);
        }
        let stdin = stdin.ok_or_else(|| anyhow!("the helper has no input"))?;
        let stdout = child.stdout.take().ok_or_else(|| anyhow!("the helper has no output"))?;
        let waiting = self.waiting.clone();
        let generation = self.started.fetch_add(1, Ordering::Relaxed) + 1;
        std::thread::spawn(move || read_answers(BufReader::new(stdout), &waiting, generation));
        Ok(Running { child, stdin, generation })
    }

    /// Sends one request and waits for its answer.
    pub fn ask(&self, mut request: Value, timeout: Duration) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        request["id"] = json!(id);
        let (sender, receiver) = mpsc::channel();
        let sent = self.send(id, &request, sender);
        if sent.is_err() {
            self.waiting.lock().unwrap().remove(&id);
        }
        sent?;
        let answer = receiver.recv_timeout(timeout).map_err(|_| {
            self.waiting.lock().unwrap().remove(&id);
            anyhow!("the search took too long")
        })?;
        if answer["ok"].as_bool() == Some(true) {
            Ok(answer["result"].clone())
        } else {
            bail!("{}", answer["error"].as_str().unwrap_or("the search failed"))
        }
    }

    /// Writes the request to a running helper (started if need be), noting first which one waits for its answer.
    fn send(&self, id: u64, request: &Value, sender: mpsc::Sender<Value>) -> Result<()> {
        let mut running = self.running.lock().unwrap();
        let alive = running.as_mut().is_some_and(|current| matches!(current.child.try_wait(), Ok(None)));
        if !alive {
            *running = Some(self.start()?);
        }
        let current = running.as_mut().unwrap();
        self.waiting.lock().unwrap().insert(id, (current.generation, sender.clone()));
        if writeln!(current.stdin, "{request}").and_then(|_| current.stdin.flush()).is_ok() {
            return Ok(());
        }
        // It quit between the check and the write: once more with a new one.
        *running = Some(self.start()?);
        let current = running.as_mut().unwrap();
        self.waiting.lock().unwrap().insert(id, (current.generation, sender));
        writeln!(current.stdin, "{request}")?;
        current.stdin.flush()?;
        Ok(())
    }

    pub fn stop(&self) {
        if let Some(mut running) = self.running.lock().unwrap().take() {
            let _ = running.child.kill();
            let _ = running.child.wait();
        }
    }
}

/// A helper that runs to its end. Each line it prints is one JSON event, handed to `on_event`; the last one
/// (`finished` or `error`) is also what `wait` returns.
pub struct Task {
    child: Arc<Mutex<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
}

impl Task {
    pub fn start(
        arguments: &[&str], job: &Option<Job>, mut on_event: impl FnMut(Value) + Send + 'static,
        on_end: impl FnOnce() + Send + 'static,
    ) -> Result<Task> {
        let mut child = command(arguments)?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| anyhow!("can't start the helper: {error}"))?;
        if let Some(job) = job {
            job.add(&child);
        }
        let mut stdin = child.stdin.take();
        if handing_key() {
            give_key(&mut stdin);
        }
        let stdout = child.stdout.take().ok_or_else(|| anyhow!("the helper has no output"))?;
        let child = Arc::new(Mutex::new(child));
        let watched = child.clone();
        std::thread::spawn(move || {
            let mut ended = false;
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Ok(value) = serde_json::from_str::<Value>(&line) {
                    ended = ended || matches!(value["event"].as_str(), Some("finished" | "error"));
                    on_event(value);
                }
            }
            let _ = watched.lock().unwrap().wait();
            if !ended {
                on_event(json!({"event": "error", "error": "the helper stopped unexpectedly", "died": true}));
            }
            on_end();
        });
        Ok(Task { child, stdin: Mutex::new(stdin) })
    }

    /// The helper's process id, so that its own share of the processor is not counted as someone else's load.
    pub fn pid(&self) -> Option<u32> {
        Some(self.child.lock().unwrap().id())
    }

    /// A line to the helper: `pause`, `resume`, `stop` or `quit`.
    pub fn tell(&self, word: &str) {
        if let Some(stdin) = self.stdin.lock().unwrap().as_mut() {
            let _ = writeln!(stdin, "{word}");
            let _ = stdin.flush();
        }
    }

    /// Waits until the helper has ended, `limit` at the most. Returns whether it has.
    pub fn ended_within(&self, limit: Duration) -> bool {
        let until = std::time::Instant::now() + limit;
        loop {
            // While it is ending, the thread that reads its output holds the lock to wait for it.
            if let Ok(mut child) = self.child.try_lock() {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return true;
                }
            }
            if std::time::Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    pub fn kill(&self) {
        let _ = self.child.lock().unwrap().kill();
    }
}

/// Runs a helper command that prints one JSON line and ends (`status`, `estimate`).
pub fn once(arguments: &[&str]) -> Result<Value> {
    let mut command = command(arguments)?;
    let handing = handing_key();
    command.stdin(if handing { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = command.spawn()?;
    if handing {
        let mut input = child.stdin.take();
        give_key(&mut input);
        // Closing the input ends what the helper may read after the key.
        drop(input);
    }
    let output = child.wait_with_output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().last().ok_or_else(|| anyhow!("the helper said nothing"))?;
    let value: Value = serde_json::from_str(line)?;
    if value["event"].as_str() == Some("error") {
        bail!("{}", value["error"].as_str().unwrap_or("the helper failed"));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_that_quits_fails_only_its_own_requests() {
        let waiting: Waiting = Arc::default();
        let (old_sender, old_receiver) = mpsc::channel();
        let (new_sender, new_receiver) = mpsc::channel();
        let (answered_sender, answered_receiver) = mpsc::channel();
        waiting.lock().unwrap().insert(1, (1, old_sender));
        waiting.lock().unwrap().insert(2, (1, answered_sender));
        // Sent to the helper started after the first one quit, before the first one's output was read to its end.
        waiting.lock().unwrap().insert(3, (2, new_sender));
        read_answers(
            &b"{\"id\": 2, \"ok\": true, \"result\": 7}
"[..],
            &waiting,
            1,
        );
        assert_eq!(answered_receiver.try_recv().unwrap()["result"], 7);
        assert_eq!(old_receiver.try_recv().unwrap()["error"], "the search helper stopped");
        assert!(new_receiver.try_recv().is_err());
        assert_eq!(waiting.lock().unwrap().len(), 1);
    }
}
