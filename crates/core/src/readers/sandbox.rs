//! The reader process. Everything that parses a person's file (PDF text, Office and text files, pictures and their
//! EXIF) runs in a child of the helper (`effodio-helper reader`), which gets the bytes of one file at a time and gives
//! back text or pixels over a pipe, every length checked. The child can read no file of the person and cannot reach
//! the key or the index (it is sent only bytes), cannot use the network or start another program, and is held to a
//! memory limit and a time limit.
//!
//! Every file gets a child of its own, which is ended with it: one that a hostile file has taken over never sees another
//! file, and can't put the words of one into the text of the next. The next child is started ahead, so that the next
//! file does not wait for it.
//!
//! A file that ends two children, alone with each, or that a child says it cannot open, is marked as one that could not
//! be read, with the reason. When no child can be started at all (`NoReader`) that is held against no file: it waits,
//! and nothing is read without the child.
//!
//! Where no reader is installed (small tools, tests of the parsers) the same functions read the file in this process.

use super::{images, office, pdf, Picture};
use anyhow::{anyhow, bail, Result};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(windows)]
use super::confine;

/// The most bytes of one file that are handed to the reader.
pub const MAX_FILE: u64 = 512 << 20;
/// The most a reply may hold: a picture of 4096 x 4096 is 48 MiB.
const MAX_REPLY: u64 = 256 << 20;

/// What a reader writes first, so that anything else on its output before it (a test program's own words) is skipped.
const MAGIC: &[u8; 16] = b"\0effodio-reader\0";

const OP_PDF: u8 = 1;
const OP_OFFICE: u8 = 2;
#[doc(hidden)]
pub const OP_PICTURE: u8 = 3;
const OP_EXIF: u8 = 4;
/// A picture in a format only Windows has a codec for (HEIC, AVIF, RAW...).
#[doc(hidden)]
pub const OP_WIC: u8 = 5;
/// Pages of a PDF as pictures, by Windows' PDF reader.
#[doc(hidden)]
pub const OP_RENDER: u8 = 6;

/// What Windows read in a picture: the words, or why they were not read.
pub type Words = std::result::Result<String, String>;

/// Where the reader puts the words it read in a picture, in the map of what the camera wrote (it is taken out again).
const WORDS_KEY: &str = "\u{0}words";

/// How long and how much the reader may take.
#[derive(Clone, Debug)]
pub struct Limits {
    /// Memory of the reader process, in bytes.
    pub memory: usize,
    /// Time for any file, plus `per_mib` for each MiB of it, up to `cap`.
    pub base: Duration,
    pub per_mib: Duration,
    pub cap: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            memory: 3 << 30,
            base: Duration::from_secs(20),
            per_mib: Duration::from_secs(2),
            cap: Duration::from_secs(120),
        }
    }
}

impl Limits {
    pub fn time_for(&self, bytes: usize) -> Duration {
        (self.base + self.per_mib.mul_f64(bytes as f64 / (1u64 << 20) as f64)).min(self.cap)
    }
}

/// The file could not be read by the reader: it ended it, or it ended by itself. The words are for the person.
#[derive(Debug)]
pub struct Unreadable(pub String);

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unreadable {}

/// No reader could be started on this computer, so this file was not looked at. It is not the file's fault: the file
/// waits, and is read when a reader starts again.
#[derive(Debug)]
pub struct NoReader(pub String);

impl std::fmt::Display for NoReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{UNREADABLE_START} could not be started ({})", self.0)
    }
}

impl std::error::Error for NoReader {}

/// What Windows said when the reader could not be started.
pub fn why_no_reader(error: &anyhow::Error) -> Option<String> {
    error.downcast_ref::<NoReader>().map(|no| no.0.clone())
}

/// Whether `error` says that there was no reader to read the file with.
pub fn is_no_reader(error: &anyhow::Error) -> bool {
    error.downcast_ref::<NoReader>().is_some()
}

/// How the words for the person begin when the reader had to be ended for a file.
pub const UNREADABLE_START: &str = "Effodio's safe reader";

/// Whether `error` says that the reader had to be ended for this file (not an ordinary "can't read this file").
pub fn is_unreadable(error: &anyhow::Error) -> bool {
    error.downcast_ref::<Unreadable>().is_some()
}

// ------------------------------------------------------------------------------------------------ frames

fn put_request(out: &mut impl Write, op: u8, extension: &str, data: &[u8]) -> std::io::Result<()> {
    let extension = extension.as_bytes();
    let extension = &extension[..extension.len().min(255)];
    out.write_all(&[op, extension.len() as u8])?;
    out.write_all(extension)?;
    out.write_all(&(data.len() as u64).to_le_bytes())?;
    out.write_all(data)?;
    out.flush()
}

fn read_exact_into(input: &mut impl Read, length: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let got = input.take(length).read_to_end(&mut bytes)?;
    if got as u64 != length {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}

/// (op, extension, bytes), or `None` at the end of the input.
fn take_request(input: &mut impl Read) -> std::io::Result<Option<(u8, String, Vec<u8>)>> {
    let mut head = [0u8; 2];
    match input.read_exact(&mut head) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let extension = String::from_utf8_lossy(&read_exact_into(input, head[1] as u64)?).into_owned();
    let mut length = [0u8; 8];
    input.read_exact(&mut length)?;
    let length = u64::from_le_bytes(length);
    if length > MAX_FILE {
        return Err(std::io::Error::other("a file larger than the reader takes"));
    }
    Ok(Some((head[0], extension, read_exact_into(input, length)?)))
}

fn put_reply(out: &mut impl Write, ok: bool, payload: &[u8]) -> std::io::Result<()> {
    out.write_all(&[u8::from(!ok)])?;
    out.write_all(&(payload.len() as u64).to_le_bytes())?;
    out.write_all(payload)?;
    out.flush()
}

fn take_reply(input: &mut impl Read) -> std::io::Result<(bool, Vec<u8>)> {
    let mut head = [0u8; 9];
    input.read_exact(&mut head)?;
    let length = u64::from_le_bytes(head[1..9].try_into().expect("eight bytes"));
    if length > MAX_REPLY {
        return Err(std::io::Error::other("a reply longer than the reader may give"));
    }
    Ok((head[0] == 0, read_exact_into(input, length)?))
}

// ------------------------------------------------------------------------------------------------ the child

fn picture_payload(picture: &Picture, exif: &serde_json::Map<String, serde_json::Value>) -> Vec<u8> {
    let exif = serde_json::to_vec(exif).unwrap_or_default();
    let mut out = Vec::with_capacity(12 + exif.len() + picture.rgb.len());
    out.extend((picture.width as u32).to_le_bytes());
    out.extend((picture.height as u32).to_le_bytes());
    out.extend((exif.len() as u32).to_le_bytes());
    out.extend(exif);
    out.extend(&picture.rgb);
    out
}

/// The words Windows reads in a picture, for a reader that was asked for them (extension `ocr`).
#[cfg(windows)]
fn with_words(
    extension: &str, picture: &Picture, mut exif: serde_json::Map<String, serde_json::Value>,
) -> serde_json::Map<String, serde_json::Value> {
    if extension == "ocr" {
        let said = match super::winrt::ocr(picture) {
            Ok(words) => serde_json::json!({"words": words}),
            Err(error) => {
                serde_json::json!({"error": format!("Windows could not read the words in the picture ({error})")})
            }
        };
        exif.insert(WORDS_KEY.into(), said);
    }
    exif
}

#[cfg(not(windows))]
fn with_words(
    _extension: &str, _picture: &Picture, exif: serde_json::Map<String, serde_json::Value>,
) -> serde_json::Map<String, serde_json::Value> {
    exif
}

/// Pages of a PDF as pictures: the extension is `side;ocr or -;page,page!,...` (a `!` after a page asks for its words).
/// The reply: the number of pages, the number that follow, and for each its number, size, words and pixels.
#[cfg(windows)]
fn render(extension: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    let mut parts = extension.splitn(3, ';');
    let side: u32 = parts.next().and_then(|side| side.parse().ok()).unwrap_or(1280).clamp(64, 4096);
    let wanted: Vec<(usize, bool)> = parts
        .nth(1)
        .unwrap_or_default()
        .split(',')
        .filter_map(|page| Some((page.trim_end_matches('!').parse().ok()?, page.ends_with('!'))))
        .collect();
    let file = super::winrt::PdfFile::from_bytes(bytes)?;
    let mut out = Vec::new();
    out.extend((file.pages() as u32).to_le_bytes());
    let mut made: Vec<Vec<u8>> = Vec::new();
    for (index, words) in wanted {
        if index >= file.pages() {
            continue;
        }
        let Ok(picture) = file.render(index, side) else { continue };
        let said = if words {
            match super::winrt::ocr(&picture) {
                Ok(words) => (1u8, words),
                Err(error) => (2u8, format!("Windows could not read the words in the picture ({error})")),
            }
        } else {
            (0u8, String::new())
        };
        let mut one = Vec::new();
        one.extend((index as u32).to_le_bytes());
        one.extend((picture.width as u32).to_le_bytes());
        one.extend((picture.height as u32).to_le_bytes());
        one.push(said.0);
        one.extend((said.1.len() as u32).to_le_bytes());
        one.extend(said.1.as_bytes());
        one.extend(&picture.rgb);
        made.push(one);
    }
    out.extend((made.len() as u32).to_le_bytes());
    for one in made {
        out.extend(one);
    }
    Ok(out)
}

#[cfg(not(windows))]
fn render(_extension: &str, _bytes: &[u8]) -> Result<Vec<u8>> {
    bail!("this computer has no reader of PDF pages as pictures")
}

fn answer(op: u8, extension: &str, bytes: Vec<u8>) -> Result<Vec<u8>> {
    Ok(match op {
        OP_PDF => serde_json::to_vec(&pdf::page_texts_bytes(&bytes)?)?,
        OP_OFFICE => {
            let parts: Vec<(Option<String>, String)> =
                office::read_bytes(extension, bytes)?.into_iter().map(|part| (part.label, part.text)).collect();
            serde_json::to_vec(&parts)?
        }
        OP_PICTURE => {
            let picture = images::load_bytes(&bytes)?;
            picture_payload(&picture, &with_words(extension, &picture, images::exif_bytes(&bytes)))
        }
        OP_WIC => {
            #[cfg(windows)]
            {
                let picture = super::winrt::decode_bytes(&bytes, images::MAX_SIDE)?;
                picture_payload(&picture, &with_words(extension, &picture, images::exif_bytes(&bytes)))
            }
            #[cfg(not(windows))]
            bail!("this computer has no other picture codecs")
        }
        OP_RENDER => render(extension, &bytes)?,
        OP_EXIF => serde_json::to_vec(&images::exif_bytes(&bytes))?,
        _ => bail!("not a request this reader knows"),
    })
}

/// The reader's main loop: files in on the standard input, answers out on the standard output, until the input ends.
pub fn serve() -> std::io::Result<()> {
    serve_hooked(&|_| None)
}

/// As `serve`, for tests of the pool: `before` sees the bytes of each file first and may hang, die or answer in place
/// of the parsers.
#[doc(hidden)]
pub fn serve_hooked(before: &dyn Fn(&[u8]) -> Option<Vec<u8>>) -> std::io::Result<()> {
    serve_ops(&|_, bytes| before(bytes))
}

/// What a test's reader runs first: the kind of request and the bytes, and an answer that stands in for the parsers.
#[doc(hidden)]
pub type Hook<'a> = dyn Fn(u8, &[u8]) -> Option<Vec<u8>> + 'a;

/// As `serve_hooked`, with the kind of request too (the `OP_` numbers), for tests that end the reader in one of them.
#[doc(hidden)]
pub fn serve_ops(before: &Hook) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        // A crash is for the parent to see, not for a Windows dialog to show.
        // SAFETY: only sets this process's own error mode.
        unsafe {
            windows_sys::Win32::System::Diagnostics::Debug::SetErrorMode(
                windows_sys::Win32::System::Diagnostics::Debug::SEM_FAILCRITICALERRORS
                    | windows_sys::Win32::System::Diagnostics::Debug::SEM_NOGPFAULTERRORBOX,
            )
        };
    }
    let mut input = std::io::BufReader::with_capacity(1 << 16, std::io::stdin().lock());
    let mut output = std::io::BufWriter::with_capacity(1 << 16, std::io::stdout().lock());
    output.write_all(MAGIC)?;
    output.flush()?;
    // A page tree with thousands of levels needs more stack than a thread has by default.
    while let Some((op, extension, bytes)) = take_request(&mut input)? {
        if let Some(payload) = before(op, &bytes) {
            put_reply(&mut output, true, &payload)?;
            continue;
        }
        let result = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| answer(op, &extension, bytes))))
            .map_err(std::io::Error::other)?
            .join();
        match result {
            Ok(Ok(Ok(payload))) => put_reply(&mut output, true, &payload)?,
            Ok(Ok(Err(error))) => put_reply(&mut output, false, format!("{error:#}").as_bytes())?,
            _ => put_reply(&mut output, false, b"the reader gave up on this file")?,
        }
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------------ the pool

/// How to start a reader: the program and its arguments.
#[derive(Clone, Debug)]
pub struct Start {
    pub program: std::path::PathBuf,
    pub arguments: Vec<String>,
}

type Frame = std::io::Result<(bool, Vec<u8>)>;

struct Worker {
    #[cfg(windows)]
    child: confine::Confined,
    #[cfg(not(windows))]
    child: std::process::Child,
    /// Taken by the one file it is for.
    stdin: Option<Box<dyn Write + Send>>,
    replies: std::sync::mpsc::Receiver<Frame>,
}

impl Worker {
    fn pid(&self) -> Option<u32> {
        #[cfg(windows)]
        {
            self.child.pid()
        }
        #[cfg(not(windows))]
        {
            Some(self.child.id())
        }
    }

    /// Whether it is still there and has said nothing yet.
    fn waits(&self) -> bool {
        matches!(self.replies.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty))
    }

    /// How it ended, when that can be told.
    #[allow(clippy::unused_self)]
    fn exit_code(&self) -> Option<u32> {
        #[cfg(windows)]
        {
            self.child.exit_code()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    fn kill(&mut self) {
        #[cfg(windows)]
        self.child.kill();
        #[cfg(not(windows))]
        let _ = self.child.kill();
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.kill();
        #[cfg(not(windows))]
        let _ = self.child.wait();
    }
}

pub struct Pool(Arc<Inner>);

struct Inner {
    start: Start,
    limits: Limits,
    spare: Mutex<Spare>,
    #[cfg(windows)]
    container: Mutex<Option<Arc<confine::Container>>>,
    /// How many readers at most are started ahead.
    ahead: usize,
    /// Readers started so far (for the tests and the status).
    started: std::sync::atomic::AtomicUsize,
    /// Since when no reader starts, and why.
    broken: Mutex<Option<(Instant, String)>>,
}

/// Readers that have seen no file yet.
#[derive(Default)]
struct Spare {
    ready: Vec<Worker>,
    coming: usize,
}

/// How long the pool says "no reader" without trying again: every file of a run asks, and a start that fails can take a
/// minute to do so.
const TRY_AGAIN_AFTER: Duration = Duration::from_secs(60);

fn held<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

static POOL: OnceLock<Pool> = OnceLock::new();

/// From now on every file of the kinds above is read by a reader process started as `start`. Returns whether this
/// installed it (the first call does; later ones change nothing).
pub fn install(start: Start, limits: Limits) -> bool {
    let pool = Pool::new(start, limits, 1);
    POOL.set(pool).is_ok()
}

pub fn installed() -> bool {
    POOL.get().is_some()
}

/// How many reader processes were started since the pool was installed.
pub fn started() -> usize {
    POOL.get().map_or(0, Pool::started)
}

impl Inner {
    fn spawn(&self) -> Result<Worker> {
        self.started.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        #[cfg(windows)]
        let mut child = {
            let container = {
                let mut slot = held(&self.container);
                if slot.is_none() {
                    *slot = Some(Arc::new(confine::Container::new(&self.start.program)?));
                }
                slot.clone().expect("just made")
            };
            container.start(&self.start.program, &self.start.arguments, self.limits.memory)?
        };
        #[cfg(not(windows))]
        let mut child = {
            use std::process::{Command, Stdio};
            Command::new(&self.start.program)
                .args(&self.start.arguments)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?
        };
        #[cfg(windows)]
        let (stdin, stdout): (Box<dyn Write + Send>, Box<dyn Read + Send>) =
            (Box::new(child.stdin.take().expect("piped")), Box::new(child.stdout.take().expect("piped")));
        #[cfg(not(windows))]
        let (stdin, mut stdout): (Box<dyn Write + Send>, Box<dyn Read + Send>) =
            (Box::new(child.stdin.take().expect("piped")), Box::new(child.stdout.take().expect("piped")));
        let (send, replies) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut stdout = std::io::BufReader::with_capacity(1 << 16, stdout);
            // Anything before the marker is not ours.
            let mut seen: Vec<u8> = Vec::with_capacity(MAGIC.len());
            let mut byte = [0u8; 1];
            let mut skipped = 0usize;
            while seen.as_slice() != MAGIC.as_slice() {
                if skipped > 1 << 16 || stdout.read_exact(&mut byte).is_err() {
                    let _ = send.send(Err(std::io::ErrorKind::UnexpectedEof.into()));
                    return;
                }
                skipped += 1;
                if seen.len() == MAGIC.len() {
                    seen.remove(0);
                }
                seen.push(byte[0]);
            }
            let _ = send.send(Ok((true, Vec::new()))); // ready
            loop {
                let frame = take_reply(&mut stdout);
                let over = frame.is_err();
                if send.send(frame).is_err() || over {
                    break;
                }
            }
        });
        match replies.recv_timeout(Duration::from_secs(60)) {
            Ok(Ok(_)) => Ok(Worker { child, stdin: Some(stdin), replies }),
            _ => {
                #[cfg(windows)]
                {
                    std::thread::sleep(Duration::from_millis(300));
                    let code = child.exit_code();
                    child.kill();
                    bail!("it did not start (it ended with code {})", code.map_or("none".into(), |c| format!("{c:#x}")))
                }
                #[cfg(not(windows))]
                bail!("it did not start")
            }
        }
    }

    /// A reader that has seen no file, and the next one started ahead while this one works.
    fn take(self: &Arc<Self>) -> Result<Worker> {
        let ready = {
            let mut spare = held(&self.spare);
            // One that was ended while it waited is of no use any more.
            spare.ready.retain(Worker::waits);
            let ready = spare.ready.pop();
            if spare.ready.len() + spare.coming < self.ahead {
                spare.coming += 1;
                let pool = Arc::clone(self);
                std::thread::spawn(move || {
                    let made = pool.spawn();
                    let mut spare = held(&pool.spare);
                    spare.coming -= 1;
                    spare.ready.extend(made.ok());
                });
            }
            ready
        };
        match ready {
            Some(worker) => Ok(worker),
            // Once more: the first start of a program can fail while a virus scanner looks at it.
            None => self.spawn().or_else(|_| self.spawn()),
        }
    }

    /// One try in a reader of its own: the reply, or why the reader had to be ended. The time covers sending the file
    /// too: a reader that stops taking it would hold up the helper for ever.
    fn once(
        self: &Arc<Self>, op: u8, extension: &str, data: &[u8], limit: Duration,
    ) -> std::result::Result<(bool, Vec<u8>), Gone> {
        let mut worker = self.take().map_err(|error| Gone::NotStarted(format!("{error:#}")))?;
        let Some(mut stdin) = worker.stdin.take() else { return Err(Gone::Died(None)) };
        let outcome = std::thread::scope(|scope| {
            scope.spawn(move || {
                let _ = put_request(&mut stdin, op, extension, data);
                // The input stays open until the reader is ended: it is what a reader waits on.
                stdin
            });
            let outcome = match worker.replies.recv_timeout(limit) {
                Ok(Ok(reply)) => Ok(reply),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(Gone::Slow),
                Ok(Err(_)) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    Err(Gone::Died(worker.exit_code()))
                }
            };
            // It has done its work, or never will; the write above ends with it.
            worker.kill();
            outcome
        });
        outcome
    }
}

impl Pool {
    /// `ahead`: how many readers are kept started for the files to come.
    pub fn new(start: Start, limits: Limits, ahead: usize) -> Pool {
        Pool(Arc::new(Inner {
            start,
            limits,
            spare: Mutex::default(),
            #[cfg(windows)]
            container: Mutex::new(None),
            ahead,
            started: std::sync::atomic::AtomicUsize::new(0),
            broken: Mutex::new(None),
        }))
    }

    pub fn pdf(&self, data: &[u8]) -> Result<Vec<String>> {
        Ok(serde_json::from_slice(&self.call(OP_PDF, "", data)?)?)
    }

    /// Any bytes at all, for the tests of the pool: the answer is whatever the reader's hook gives.
    #[doc(hidden)]
    pub fn raw(&self, data: &[u8]) -> Result<Vec<u8>> {
        self.call(OP_EXIF, "", data)
    }

    /// How many readers were started by this pool.
    pub fn started(&self) -> usize {
        self.0.started.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The process numbers of the readers that are waiting for a file (for the tests), once `count` of them are.
    #[doc(hidden)]
    pub fn idle_pids(&self, count: usize) -> Vec<u32> {
        for _ in 0..600 {
            let pids: Vec<u32> = held(&self.0.spare).ready.iter().filter_map(Worker::pid).collect();
            if pids.len() >= count {
                return pids;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Vec::new()
    }

    /// Says at once when no reader starts on this computer, before a file is opened for one.
    fn ready(&self) -> Result<()> {
        match &*held(&self.0.broken) {
            Some((since, why)) if since.elapsed() < TRY_AGAIN_AFTER => Err(NoReader(why.clone()).into()),
            _ => Ok(()),
        }
    }

    /// The reply for one file. A file that ends its reader gets one more go, in another one; one that took too long gets
    /// three times as long then. After that it is the file.
    pub fn call(&self, op: u8, extension: &str, data: &[u8]) -> Result<Vec<u8>> {
        self.ready()?;
        let mut limit = self.0.limits.time_for(data.len());
        let (mut died, mut slow) = (false, false);
        let why = loop {
            match self.0.once(op, extension, data, limit) {
                Ok((worked, payload)) => {
                    *held(&self.0.broken) = None;
                    if worked {
                        return Ok(payload);
                    }
                    bail!("{}", String::from_utf8_lossy(&payload));
                }
                Err(Gone::NotStarted(why)) => {
                    *held(&self.0.broken) = Some((Instant::now(), why.clone()));
                    return Err(NoReader(why).into());
                }
                Err(Gone::Died(code)) if died => break describe_death(code),
                Err(Gone::Died(_)) => died = true,
                Err(Gone::Slow) if slow => break format!("it took longer than {} seconds to read", limit.as_secs()),
                Err(Gone::Slow) => {
                    slow = true;
                    limit *= 3;
                }
            }
        };
        Err(anyhow::Error::new(Unreadable(format!("{UNREADABLE_START} could not open this file: {why}. {LEFT_OUT}"))))
    }
}

/// What happens to a file that could not be read, in the words for the person.
const LEFT_OUT: &str = "The file is left out until it changes or you choose to try it again.";

enum Gone {
    NotStarted(String),
    Died(Option<u32>),
    Slow,
}

/// What the way a reader ended says, in words.
fn describe_death(code: Option<u32>) -> String {
    match code {
        Some(0xC000_00FD) => {
            "reading it used up all the program's stack, as a damaged or booby-trapped file does".into()
        }
        Some(0xC000_0005) => "reading it crashed the reader".into(),
        Some(0xC000_0409 | 0xC000_0017 | 0xC000_009A) => {
            "reading it stopped the reader, most likely because it needed more memory than the reader may use".into()
        }
        Some(0xE0DE_0001) => "the reader was ended".into(),
        Some(code) => format!("the reader stopped by itself (code {code:#x})"),
        None => "the reader stopped by itself".into(),
    }
}

/// The bytes of a file for the reader; when none starts on this computer the file is not even opened.
fn for_reader(path: &Path) -> Result<Vec<u8>> {
    if let Some(pool) = pool() {
        pool.ready()?;
    }
    read_file(path)
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    if size > MAX_FILE {
        bail!("the file is larger than {} MB, more than can be read safely", MAX_FILE >> 20);
    }
    let mut bytes = Vec::with_capacity(size as usize);
    Read::by_ref(&mut file).take(MAX_FILE).read_to_end(&mut bytes)?;
    Ok(bytes)
}

// ------------------------------------------------------------------------------------------------ what the readers call

fn pool() -> Option<&'static Pool> {
    POOL.get()
}

/// A reader that answered "this is not a file I can read" has given its word on these very bytes: the file is left out
/// like one that ended the reader.
fn settled(error: anyhow::Error) -> anyhow::Error {
    if is_unreadable(&error) || is_no_reader(&error) {
        return error;
    }
    anyhow::Error::new(Unreadable(format!("{UNREADABLE_START} could not open this file: {error}. {LEFT_OUT}")))
}

pub fn pdf_texts(path: &Path) -> Result<Vec<String>> {
    let bytes = for_reader(path)?;
    match pool() {
        Some(pool) => Ok(serde_json::from_slice(&pool.call(OP_PDF, "", &bytes).map_err(settled)?)?),
        None => pdf::page_texts_bytes(&bytes),
    }
}

pub fn office_parts(path: &Path) -> Result<Vec<office::Part>> {
    let extension = crate::kinds::extension(path);
    // Plain text is only decoded: there is nothing in it to be hostile, and a process for each note would only slow
    // the indexing down. Every format that is taken apart (packed, marked up) goes to the reader.
    let plain = !matches!(
        extension.as_str(),
        "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "epub" | "rtf" | "html" | "htm"
    );
    let bytes = if plain { read_file(path)? } else { for_reader(path)? };
    match pool().filter(|_| !plain) {
        Some(pool) => {
            let parts: Vec<(Option<String>, String)> =
                serde_json::from_slice(&pool.call(OP_OFFICE, &extension, &bytes).map_err(settled)?)?;
            Ok(parts.into_iter().map(|(label, text)| office::Part { label, text }).collect())
        }
        None => office::read_bytes(&extension, bytes),
    }
}

/// What the reader sent back for a picture: its size, what the camera wrote, the words it read (when asked), the pixels.
fn picture_of(payload: &[u8]) -> Result<(Picture, serde_json::Map<String, serde_json::Value>, Option<Words>)> {
    if payload.len() < 12 {
        bail!("the reader gave a picture that is too short");
    }
    let word = |at: usize| u32::from_le_bytes(payload[at..at + 4].try_into().expect("four bytes")) as usize;
    let (width, height, exif_length) = (word(0), word(4), word(8));
    let exif_end = 12usize.checked_add(exif_length).filter(|end| *end <= payload.len());
    let Some(exif_end) = exif_end else { bail!("the reader gave a picture that does not add up") };
    if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
        bail!("the reader gave a picture of a size that cannot be");
    }
    if payload.len() - exif_end != width * height * 3 {
        bail!("the reader gave a picture whose pixels do not fit its size");
    }
    let mut exif: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&payload[12..exif_end]).unwrap_or_default();
    let words = exif.remove(WORDS_KEY).map(|said| match said["words"].as_str() {
        Some(words) => Ok(words.to_string()),
        None => Err(said["error"].as_str().unwrap_or("the words in the picture were not read").to_string()),
    });
    Ok((Picture { width, height, rgb: payload[exif_end..].to_vec() }, exif, words))
}

/// The picture and what the camera wrote about it, from one read of the file; with the words in it when `ocr` is asked
/// and a reader did the reading (otherwise `None`, and the caller reads them).
pub fn picture_with_exif(
    path: &Path, ocr: bool,
) -> Result<(Picture, serde_json::Map<String, serde_json::Value>, Option<Words>)> {
    let bytes = for_reader(path)?;
    match pool() {
        Some(pool) => {
            let payload = pool.call(OP_PICTURE, if ocr { "ocr" } else { "" }, &bytes).map_err(|error| {
                // A header that claims more pixels than can be held is the last word on these bytes, and no other
                // decoder may be given them; any other refusal may still be a format only Windows can open.
                if error.to_string().contains(images::OVERSIZE) {
                    settled(error)
                } else {
                    error
                }
            })?;
            picture_of(&payload)
        }
        None => Ok((images::load_bytes(&bytes)?, images::exif_bytes(&bytes), None)),
    }
}

/// A picture in a format only Windows has a codec for (HEIC, AVIF, RAW...), decoded by the reader when there is one.
#[cfg(windows)]
pub fn wic_picture(
    path: &Path, ocr: bool,
) -> Result<(Picture, serde_json::Map<String, serde_json::Value>, Option<Words>)> {
    let bytes = for_reader(path)?;
    match pool() {
        Some(pool) => picture_of(&pool.call(OP_WIC, if ocr { "ocr" } else { "" }, &bytes)?),
        None => Ok((super::winrt::decode_bytes(&bytes, images::MAX_SIDE)?, images::exif_bytes(&bytes), None)),
    }
}

/// Pages of a PDF as pictures about `side` pixels on the longer side. `wanted` are page numbers from 0 and whether the
/// words in the picture are wanted too (read by the reader when there is one, otherwise left to the caller).
#[cfg(windows)]
pub struct Rendered {
    /// How many pages the PDF has, as Windows counts them.
    pub pages: usize,
    pub done: Vec<Page>,
}

/// A page that was made a picture: its number from 0, the picture, the words when the reader read them.
#[cfg(windows)]
pub type Page = (usize, Picture, Option<Words>);

#[cfg(windows)]
pub fn render_pdf_pages(path: &Path, wanted: &[(usize, bool)], side: u32) -> Result<Rendered> {
    let bytes = for_reader(path)?;
    let Some(pool) = pool() else {
        let file = super::winrt::PdfFile::from_bytes(&bytes)?;
        let done = wanted
            .iter()
            .filter(|(index, _)| *index < file.pages())
            .filter_map(|(index, _)| Some((*index, file.render(*index, side).ok()?, None)))
            .collect();
        return Ok(Rendered { pages: file.pages(), done });
    };
    let mut out = Rendered { pages: 0, done: Vec::new() };
    // A dozen pages to a request keeps every reply far below what the reader may send.
    for part in wanted.chunks(12) {
        let list: Vec<String> =
            part.iter().map(|(index, words)| format!("{index}{}", if *words { "!" } else { "" })).collect();
        let payload = pool.call(OP_RENDER, &format!("{side};-;{}", list.join(",")), &bytes)?;
        let (pages, done) = rendered_of(&payload)?;
        out.pages = pages;
        out.done.extend(done);
    }
    if wanted.is_empty() {
        out.pages = rendered_of(&pool.call(OP_RENDER, &format!("{side};-;"), &bytes)?)?.0;
    }
    Ok(out)
}

#[cfg(windows)]
fn rendered_of(payload: &[u8]) -> Result<(usize, Vec<Page>)> {
    let mut at = 0usize;
    let mut take = |count: usize| -> Result<&[u8]> {
        let end = at.checked_add(count).filter(|end| *end <= payload.len());
        let Some(end) = end else { bail!("the reader gave pages that do not add up") };
        let part = &payload[at..end];
        at = end;
        Ok(part)
    };
    let number = |bytes: &[u8]| u32::from_le_bytes(bytes.try_into().expect("four bytes")) as usize;
    let pages = number(take(4)?);
    let count = number(take(4)?);
    let mut done = Vec::new();
    for _ in 0..count.min(64) {
        let index = number(take(4)?);
        let (width, height) = (number(take(4)?), number(take(4)?));
        let state = take(1)?[0];
        let length = number(take(4)?);
        let words = String::from_utf8_lossy(take(length)?).into_owned();
        if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
            bail!("the reader gave a page of a size that cannot be");
        }
        let rgb = take(width.saturating_mul(height).saturating_mul(3))?.to_vec();
        let said = match state {
            1 => Some(Ok(words)),
            2 => Some(Err(words)),
            _ => None,
        };
        done.push((index, Picture { width, height, rgb }, said));
    }
    Ok((pages, done))
}

pub fn exif_of(path: &Path) -> Result<serde_json::Map<String, serde_json::Value>> {
    let bytes = for_reader(path)?;
    match pool() {
        Some(pool) => Ok(serde_json::from_slice(&pool.call(OP_EXIF, "", &bytes)?).unwrap_or_default()),
        None => Ok(images::exif_bytes(&bytes)),
    }
}

/// Takes away what starting a reader gave: the container's entry on the program's own files and the container itself.
/// For the uninstaller; a reader started afterwards makes them again.
pub fn forget(program: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        confine::forget(program).map_err(|error| anyhow!("{error}"))
    }
    #[cfg(not(windows))]
    {
        let _ = program;
        Ok(())
    }
}

/// A reader of this test program's own: the program is run again with the arguments that make it the reader.
pub fn start_of_this_program(arguments: &[&str]) -> Result<Start> {
    Ok(Start {
        program: std::env::current_exe().map_err(|error| anyhow!("{error}"))?,
        arguments: arguments.iter().map(|a| (*a).to_string()).collect(),
    })
}
