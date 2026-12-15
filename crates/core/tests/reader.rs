//! The reader process: what hostile or broken files do to it, and what it may and may not do. The reader is this test
//! program started again with `child_reader` (an ignored test, so a plain run skips it); its hook lets a test make it
//! hang, eat memory, probe its own rights or behave as if a file had taken it over.

use effodio_core::readers::sandbox::{self, Limits, Pool, Start};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The file before this one, as a reader that a file has taken over would keep it.
static BEFORE: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// The reader. Files that start with a word are tests of the pool: HANG never answers, SLOW takes its time, BOMB eats
/// memory, PROBE tries what a reader must not be able to do and tells what happened, GIVE hands out the file before.
#[test]
#[ignore = "the reader process of the tests, started by them"]
fn child_reader() {
    sandbox::serve_hooked(&|bytes| {
        if bytes.starts_with(b"HANG") {
            std::thread::sleep(Duration::from_secs(3600));
        }
        if bytes.starts_with(b"SLOW") {
            std::thread::sleep(Duration::from_secs(9));
            return Some(b"got there".to_vec());
        }
        if bytes.starts_with(b"GIVE") {
            return Some(BEFORE.lock().unwrap().clone());
        }
        *BEFORE.lock().unwrap() = bytes.to_vec();
        if bytes.starts_with(b"BOMB") {
            // Never more than 3 GiB, whatever the limit does.
            let mut held: Vec<Vec<u8>> = Vec::new();
            for _ in 0..48 {
                held.push(vec![0xA5; 64 << 20]);
            }
            return Some(format!("{} blocks", held.len()).into_bytes());
        }
        if let Some(rest) = bytes.strip_prefix(b"PROBE ") {
            // folder, a file of the person in it, a port on this computer
            let text = String::from_utf8_lossy(rest).into_owned();
            let mut parts = text.split('|');
            let (folder, file, port) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
            let parent: u32 = parts.next().unwrap().parse().unwrap();
            let wrote = std::fs::write(std::path::Path::new(folder).join("written-by-reader.txt"), b"x").is_ok();
            let read = std::fs::read(file).is_ok();
            let connected = std::net::TcpStream::connect_timeout(
                &format!("127.0.0.1:{port}").parse().unwrap(),
                Duration::from_secs(3),
            )
            .is_ok();
            let spawned = Command::new("cmd.exe").args(["/c", "echo", "x"]).output().is_ok();
            let secret = std::env::vars().any(|(_, value)| value.contains("assistant-secret"));
            let (helper, lock) = the_helper_and_its_lock(parent);
            return Some(
                format!(
                    "wrote={wrote} read={read} connected={connected} spawned={spawned} secret={secret} helper={helper} \
                     lock={lock}"
                )
                .into_bytes(),
            );
        }
        None
    })
    .unwrap();
}

/// Whether the process that started this one, and the lock the helpers share, can be opened from here.
fn the_helper_and_its_lock(parent: u32) -> (bool, bool) {
    use windows_sys::Win32::System::Threading::{OpenMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: asks for a handle by number; it is not used.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, parent) };
    let name: Vec<u16> = "Local\\effodio.reader.container\0".encode_utf16().collect();
    // SAFETY: a NUL-terminated name; 0x100000 is the right to wait for it.
    let lock = unsafe { OpenMutexW(0x0010_0000, 0, name.as_ptr()) };
    (!process.is_null(), !lock.is_null())
}

/// A reader that says it is there and then takes nothing.
#[test]
#[ignore = "the deaf reader of the tests, started by them"]
fn child_deaf() {
    let mut out = std::io::stdout().lock();
    out.write_all(b"\0effodio-reader\0").unwrap();
    out.flush().unwrap();
    std::thread::sleep(Duration::from_secs(3600));
}

fn limits() -> Limits {
    Limits {
        memory: 700 << 20,
        base: Duration::from_secs(6),
        per_mib: Duration::from_secs(1),
        cap: Duration::from_secs(12),
    }
}

/// `ahead`: how many readers are started for the files to come.
fn pool_of(child: &str, ahead: usize) -> Pool {
    let start = sandbox::start_of_this_program(&[child, "--exact", "--ignored", "--test-threads=1"]).unwrap();
    Pool::new(start, limits(), ahead)
}

/// A pool that starts a reader only when a file is there, so that the readers can be counted.
fn pool() -> Pool {
    pool_of("child_reader", 0)
}

fn page(text: &str) -> Vec<u8> {
    let stream = format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_string(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    pdf(&objects)
}

fn pdf(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (number, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", number + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
    for offset in &offsets {
        out.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).bytes());
    out
}

fn self_drawing_form() -> Vec<u8> {
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /F 5 0 R >> >> >>"
            .into(),
        "<< /Length 5 >>\nstream\n/F Do\nendstream".into(),
        "<< /Type /XObject /Subtype /Form /BBox [0 0 100 100] /Length 5 /Resources << /XObject << /F 5 0 R >> >> >>\nstream\n/F Do\nendstream"
            .into(),
    ])
}

fn is_unreadable(error: &anyhow::Error) -> bool {
    sandbox::is_unreadable(error)
}

#[test]
fn an_ordinary_pdf_is_read_in_the_reader_process() {
    let pool = pool();
    let pages = pool.pdf(&page("lanternfish harbour")).unwrap();
    assert!(pages.join(" ").contains("lanternfish"), "{pages:?}");
    assert_eq!(pool.started(), 1);
}

/// A reader that a hostile file has taken over would hold every file that came after it, from any folder, and could put
/// the words of one into the text of another.
#[test]
fn no_reader_sees_a_second_file() {
    for ahead in [0, 1] {
        let pool = pool_of("child_reader", ahead);
        pool.raw(b"a letter of the person, from a folder that is shared with nobody").unwrap();
        assert_eq!(pool.raw(b"GIVE").unwrap(), b"", "the reader knew the file before");
        let pids = pool.idle_pids(ahead);
        assert_eq!(pids.len(), ahead);
        pool.raw(b"another file").unwrap();
        assert!(pool.idle_pids(ahead).iter().all(|pid| !pids.contains(pid)), "a reader waits for a second file");
    }
}

#[test]
fn a_pdf_that_draws_itself_ends_the_reader_not_the_helper_and_the_next_file_is_read() {
    let pool = pool();
    let error = pool.pdf(&self_drawing_form()).unwrap_err();
    assert!(is_unreadable(&error), "{error:#}");
    assert!(format!("{error}").contains("could not open this file"), "{error}");
    assert_eq!(pool.started(), 2, "one try and one more try alone in a fresh reader");
    assert!(pool.pdf(&page("after the bad one")).unwrap().join(" ").contains("after"));
}

#[test]
fn a_file_that_never_ends_is_cut_off_and_the_next_file_is_read() {
    let pool = pool();
    let started = Instant::now();
    let error = pool.raw(b"HANG forever").unwrap_err();
    assert!(is_unreadable(&error), "{error:#}");
    assert!(format!("{error}").contains("longer than 18 seconds"), "{error}");
    // Two tries, of 6 and 18 s, not an hour.
    assert!(started.elapsed() < Duration::from_secs(40), "{:?}", started.elapsed());
    assert!(pool.pdf(&page("after the hang")).unwrap().join(" ").contains("hang"));
}

#[test]
fn a_memory_bomb_is_held_to_the_limit_and_the_next_file_is_read() {
    let pool = pool();
    let error = pool.raw(b"BOMB").unwrap_err();
    assert!(is_unreadable(&error), "the reader was not held to its memory limit: {error:#}");
    assert!(pool.pdf(&page("after the bomb")).unwrap().join(" ").contains("bomb"));
}

/// On a slow computer an honest file takes its time: the second go has three times as much.
#[test]
fn a_file_that_takes_longer_than_the_limit_is_read_when_it_gets_more_time() {
    assert_eq!(pool().raw(b"SLOW but honest").unwrap(), b"got there");
}

/// The file is sent through a pipe, and a pipe whose other end takes nothing blocks for ever.
#[test]
fn a_reader_that_takes_nothing_is_cut_off_too() {
    let pool = pool_of("child_deaf", 0);
    let started = Instant::now();
    let error = pool.raw(&vec![7u8; 2 << 20]).unwrap_err();
    assert!(is_unreadable(&error), "{error:#}");
    // 8 s and 24 s.
    assert!(started.elapsed() < Duration::from_secs(50), "{:?}", started.elapsed());
}

/// That no reader starts (a rule on the computer, a damaged program) is not the file's fault.
#[test]
fn a_reader_that_cannot_start_is_held_against_no_file_and_is_not_asked_for_each() {
    let folder = tempfile::tempdir().unwrap();
    let start = Start { program: folder.path().join("nothing.exe"), arguments: vec!["reader".into()] };
    let pool = Pool::new(start, limits(), 1);
    let error = pool.raw(b"any file").unwrap_err();
    assert!(sandbox::is_no_reader(&error) && !is_unreadable(&error), "{error:#}");
    assert!(error.to_string().contains("could not be started"), "{error}");
    let tried = pool.started();
    for _ in 0..100 {
        assert!(sandbox::is_no_reader(&pool.raw(b"another").unwrap_err()));
    }
    assert_eq!(pool.started(), tried, "every file tried to start a reader again");
}

/// A program folder with spaces, accents, another script and brackets.
#[test]
fn the_reader_starts_from_a_folder_with_spaces_and_other_letters() {
    let folder = tempfile::Builder::new().prefix("Zoë Nguyễn (Đà Nẵng) [bản 2] ").tempdir().unwrap();
    let copy = folder.path().join("đọc.exe");
    std::fs::copy(std::env::current_exe().unwrap(), &copy).unwrap();
    let arguments = ["child_reader", "--exact", "--ignored", "--test-threads=1"].map(String::from).to_vec();
    let pool = Pool::new(Start { program: copy, arguments }, limits(), 0);
    assert_eq!(pool.raw(b"hello").unwrap(), b"{}");
}

fn taskkill(pid: u32) {
    let status =
        Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).stdout(Stdio::null()).status().unwrap();
    assert!(status.success(), "taskkill {pid}");
}

#[test]
fn a_reader_ended_from_outside_is_replaced_and_the_next_file_is_read() {
    let pool = pool_of("child_reader", 1);
    pool.pdf(&page("first")).unwrap();
    let pids = pool.idle_pids(1);
    assert_eq!(pids.len(), 1);
    taskkill(pids[0]);
    // The reader that was waiting is gone: the file is read by a new one.
    let again = pool.pdf(&page("second after the kill")).unwrap();
    assert!(again.join(" ").contains("kill"));
}

#[test]
fn the_reader_can_write_no_file_read_no_file_use_no_network_and_start_no_program() {
    let folder = tempfile::tempdir().unwrap();
    let mine = folder.path().join("owner.txt");
    std::fs::write(&mine, b"a file of the person").unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // What an assistant's door has in its surroundings: a secret that is none of the reader's business.
    // SAFETY: no other thread of this test program reads or changes this variable.
    unsafe { std::env::set_var("EFFODIO_TEST_SECRET", "assistant-secret-1234") };
    let pool = pool();

    let request = format!("PROBE {}|{}|{port}|{}", folder.path().display(), mine.display(), std::process::id());
    let answer = String::from_utf8(pool.raw(request.as_bytes()).unwrap()).unwrap();
    assert_eq!(
        answer, "wrote=false read=false connected=false spawned=false secret=false helper=false lock=false",
        "what the reader could do"
    );
    assert!(!folder.path().join("written-by-reader.txt").exists());
}

/// The reader that belongs to a program that is then ended goes with it.
#[test]
#[ignore = "the owner of a reader, started by the test that ends it"]
fn child_owner() {
    let pool = pool_of("child_reader", 1);
    pool.pdf(&page("owner")).unwrap();
    println!("READER {}", pool.idle_pids(1)[0]);
    std::io::stdout().flush().unwrap();
    std::thread::sleep(Duration::from_secs(120));
}

fn alive(pid: u32) -> bool {
    let out = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
}

#[test]
fn the_reader_dies_with_the_program_that_started_it() {
    let mut owner = Command::new(std::env::current_exe().unwrap())
        .args(["child_owner", "--exact", "--ignored", "--nocapture", "--test-threads=1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(owner.stdout.take().unwrap()).lines();
    let reader: u32 = loop {
        let line = lines.next().expect("the owner ended before it started a reader").unwrap();
        // The test harness writes "test child_owner ... " in front of what the test prints.
        if let Some(at) = line.find("READER ") {
            break line[at + 7..].trim().parse().unwrap();
        }
    };
    assert!(alive(reader), "the reader is not running");
    owner.kill().unwrap();
    owner.wait().unwrap();
    let until = Instant::now() + Duration::from_secs(15);
    while alive(reader) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(250));
    }
    assert!(!alive(reader), "the reader went on running after its program ended");
}
