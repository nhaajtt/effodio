//! Changes made while the app was closed, read from the NTFS change journal of the volume without administrator
//! rights (`FSCTL_READ_UNPRIVILEGED_USN_JOURNAL`). The journal is only ever a shortcut: on any doubt (another file system,
//! no journal on the volume, a journal that was reset or has wrapped past the saved place, too many records, a record that
//! cannot be placed on a path, any error) the answer is `Doubt` and the caller walks the folders as it always did.
//! Without administrator rights the journal gives file numbers and parent numbers but no names, so what comes out are the
//! folders in which something happened (a file made, changed, renamed, moved or deleted, a folder made, renamed, moved
//! or deleted); `catchup::refresh_folder` then looks at each of those folders only. The journal is foreign data: sizes
//! are checked before every read.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetFinalPathNameByHandleW, GetVolumeInformationW, GetVolumePathNameW, OpenFileById,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0, FILE_ID_TYPE, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, VOLUME_NAME_DOS,
};
use windows::Win32::System::IO::DeviceIoControl;

const QUERY_JOURNAL: u32 = 0x0009_00f4;
const READ_UNPRIVILEGED: u32 = 590_763;
/// Most records read in one go, and most in all: past this a walk is cheaper than placing every record on a path.
const BUFFER: usize = 1 << 20;
pub const MOST_RECORDS: usize = 400_000;

/// Where in the journal of a volume things were last seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub id: u64,
    pub next: i64,
}

impl Position {
    pub fn encode(&self) -> String {
        format!("{:x}:{}", self.id, self.next)
    }
    pub fn decode(text: &str) -> Option<Position> {
        let (id, next) = text.split_once(':')?;
        Some(Position { id: u64::from_str_radix(id, 16).ok()?, next: next.parse().ok()? })
    }
}

#[derive(Debug)]
pub enum Read {
    /// Folders (under the ones asked about) in which something happened, and where to go on from.
    Changed { paths: Vec<PathBuf>, position: Position },
    /// Why the journal cannot be trusted this time.
    Doubt(String),
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// A handle on the root folder of the volume holding `folder`, which needs no rights beyond reading attributes.
fn volume_root(folder: &Path) -> Result<(Handle, PathBuf), String> {
    let mut root = [0u16; 260];
    let name = wide(folder);
    unsafe { GetVolumePathNameW(PCWSTR(name.as_ptr()), &mut root) }.map_err(|e| format!("volume: {e}"))?;
    let length = root.iter().position(|c| *c == 0).unwrap_or(0);
    let root = PathBuf::from(String::from_utf16_lossy(&root[..length]));
    let text = wide(&root);
    let mut system = [0u16; 32];
    unsafe { GetVolumeInformationW(PCWSTR(text.as_ptr()), None, None, None, None, Some(&mut system)) }
        .map_err(|e| format!("volume information: {e}"))?;
    let system = String::from_utf16_lossy(&system[..system.iter().position(|c| *c == 0).unwrap_or(0)]);
    if system != "NTFS" {
        return Err(format!("the volume is {system}, not NTFS"));
    }
    let handle = unsafe {
        CreateFileW(
            PCWSTR(text.as_ptr()),
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            HANDLE::default(),
        )
    }
    .map_err(|e| format!("open volume: {e}"))?;
    Ok((Handle(handle), root))
}

struct Journal {
    id: u64,
    first: i64,
    next: i64,
}

fn query(volume: &Handle) -> Result<Journal, String> {
    let mut out = [0u8; 80];
    let mut written = 0u32;
    unsafe {
        DeviceIoControl(
            volume.0,
            QUERY_JOURNAL,
            None,
            0,
            Some(out.as_mut_ptr() as *mut c_void),
            out.len() as u32,
            Some(&mut written),
            None,
        )
    }
    .map_err(|e| format!("no journal ({e})"))?;
    if written < 24 {
        return Err("short answer from the journal".into());
    }
    Ok(Journal {
        id: u64::from_le_bytes(out[0..8].try_into().unwrap()),
        first: i64::from_le_bytes(out[8..16].try_into().unwrap()),
        next: i64::from_le_bytes(out[16..24].try_into().unwrap()),
    })
}

/// The place in the journal of the volume holding `folder` right now.
pub fn position(folder: &Path) -> Result<Position, String> {
    let (volume, _) = volume_root(folder)?;
    let journal = query(&volume)?;
    Ok(Position { id: journal.id, next: journal.next })
}

struct Record {
    file: u64,
    parent: u64,
}

fn path_by_id(volume: &Handle, id: u64) -> Option<PathBuf> {
    let descriptor = FILE_ID_DESCRIPTOR {
        dwSize: std::mem::size_of::<FILE_ID_DESCRIPTOR>() as u32,
        Type: FILE_ID_TYPE(0),
        Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: id as i64 },
    };
    let opened = unsafe {
        OpenFileById(
            volume.0,
            &descriptor,
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            FILE_FLAG_BACKUP_SEMANTICS,
        )
    }
    .ok()?;
    let handle = Handle(opened);
    let mut buffer = vec![0u16; 4096];
    let length = unsafe { GetFinalPathNameByHandleW(handle.0, &mut buffer, VOLUME_NAME_DOS) } as usize;
    if length == 0 || length >= buffer.len() {
        return None;
    }
    let text = String::from_utf16_lossy(&buffer[..length]);
    Some(PathBuf::from(match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_string(),
    }))
}

/// Folders by file number, as they are on disk now. A folder that is gone is replaced by the nearest one above it that the
/// journal names as its parent (its own deletion is in the journal as well).
struct Places<'a> {
    volume: &'a Handle,
    parent_of: &'a HashMap<u64, u64>,
    known: HashMap<u64, Option<PathBuf>>,
}

impl Places<'_> {
    fn folder(&mut self, id: u64) -> Option<PathBuf> {
        if let Some(found) = self.known.get(&id) {
            return found.clone();
        }
        let mut at = id;
        let mut found = None;
        for _ in 0..64 {
            if let Some(path) = path_by_id(self.volume, at) {
                found = Some(path);
                break;
            }
            match self.parent_of.get(&at) {
                Some(up) if *up != at => at = *up,
                _ => break,
            }
        }
        self.known.insert(id, found.clone());
        found
    }
}

fn under(path: &Path, root: &Path) -> bool {
    let (path, root) = (path.to_string_lossy().to_lowercase(), root.to_string_lossy().to_lowercase());
    let root = root.trim_end_matches('\\');
    path == root || path.strip_prefix(root).is_some_and(|rest| rest.starts_with('\\'))
}

/// What changed on the volume holding `roots[0]` since `since`, as paths under `roots`.
pub fn changes_since(roots: &[PathBuf], since: Position, most: usize) -> Read {
    let Some(first_root) = roots.first() else { return Read::Doubt("no folders".into()) };
    let (volume, volume_path) = match volume_root(first_root) {
        Ok(found) => found,
        Err(why) => return Read::Doubt(why),
    };
    if roots.iter().any(|root| !under(root, &volume_path)) {
        return Read::Doubt("folders on more than one volume".into());
    }
    let journal = match query(&volume) {
        Ok(found) => found,
        Err(why) => return Read::Doubt(why),
    };
    if journal.id != since.id {
        return Read::Doubt("the journal was made again".into());
    }
    if since.next < journal.first {
        return Read::Doubt("the journal has wrapped past the saved place".into());
    }
    if since.next > journal.next {
        return Read::Doubt("the saved place is ahead of the journal".into());
    }
    let mut records: Vec<Record> = Vec::new();
    let mut cursor = since.next;
    let mut buffer = vec![0u8; BUFFER];
    loop {
        // READ_USN_JOURNAL_DATA_V1: start, reason mask, return only on close, timeout, bytes to wait for, journal id, versions.
        let mut input = Vec::with_capacity(48);
        input.extend(cursor.to_le_bytes());
        input.extend(u32::MAX.to_le_bytes());
        input.extend(0u32.to_le_bytes());
        input.extend(0u64.to_le_bytes());
        input.extend(0u64.to_le_bytes());
        input.extend(journal.id.to_le_bytes());
        input.extend(2u16.to_le_bytes());
        input.extend(2u16.to_le_bytes());
        input.extend([0u8; 4]);
        let mut written = 0u32;
        let done = unsafe {
            DeviceIoControl(
                volume.0,
                READ_UNPRIVILEGED,
                Some(input.as_ptr() as *const c_void),
                input.len() as u32,
                Some(buffer.as_mut_ptr() as *mut c_void),
                buffer.len() as u32,
                Some(&mut written),
                None,
            )
        };
        if let Err(error) = done {
            return Read::Doubt(format!("reading the journal failed ({error})"));
        }
        let written = written as usize;
        if written < 8 || written > buffer.len() {
            return Read::Doubt("short answer from the journal".into());
        }
        let next = i64::from_le_bytes(buffer[0..8].try_into().unwrap());
        let mut at = 8usize;
        let before = records.len();
        while at + 60 <= written {
            let length = u32::from_le_bytes(buffer[at..at + 4].try_into().unwrap()) as usize;
            let major = u16::from_le_bytes(buffer[at + 4..at + 6].try_into().unwrap());
            if length < 60 || at + length > written || major != 2 {
                return Read::Doubt("a record that does not make sense".into());
            }
            let file = u64::from_le_bytes(buffer[at + 8..at + 16].try_into().unwrap());
            let parent = u64::from_le_bytes(buffer[at + 16..at + 24].try_into().unwrap());
            records.push(Record { file, parent });
            at += length;
        }
        if records.len() > most {
            return Read::Doubt(format!("more than {most} records"));
        }
        if next < cursor {
            return Read::Doubt("the journal went backwards".into());
        }
        let got = records.len() > before;
        cursor = next;
        if !got {
            break;
        }
    }
    let parent_of: HashMap<u64, u64> = records.iter().map(|record| (record.file, record.parent)).collect();
    let mut places = Places { volume: &volume, parent_of: &parent_of, known: HashMap::new() };
    let mut seen = HashSet::new();
    let mut paths = Vec::new();
    for record in &records {
        let Some(folder) = places.folder(record.parent) else {
            return Read::Doubt(format!(
                "a record that cannot be placed in a folder (parent {:x}, known as a file: {})",
                record.parent,
                parent_of.contains_key(&record.parent)
            ));
        };
        for root in roots {
            if under(&folder, root) {
                // Keep the folder's own spelling, as the walk does, so the index finds the file under the same name.
                let rest = folder.to_string_lossy()[root.to_string_lossy().trim_end_matches('\\').len()..].to_string();
                let kept = PathBuf::from(format!("{}{}", root.to_string_lossy().trim_end_matches('\\'), rest));
                if seen.insert(kept.clone()) {
                    paths.push(kept);
                }
                break;
            }
        }
    }
    Read::Changed { paths, position: Position { id: journal.id, next: cursor } }
}
