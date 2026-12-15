<p align="center"><img src="site/icon.png" width="112" alt=""></p>

# Effodio

**Describe it. Find it.** Effodio searches the files on your computer by what's in them: a photo by what it shows, a
PDF by what a page says, a recording or a video by the moment. Everything runs on your computer.

*Effodio* is Latin for "I dig out". It's for Windows 10 and 11 (64-bit). A Mac version is planned.

[![Effodio finding a photo, a clip, a page and a screenshot from a few words](docs/demo.gif)](https://effodio.nhaajt.com)

That's the start of the tour; the whole of it plays on [effodio.nhaajt.com](https://effodio.nhaajt.com)
([the video file](site/demo.mp4)). The pictures, the clip and the papers in it, and in the screenshots below, were
made for the tour: none of them is anyone's real file.

```
"a lighthouse at dusk"                        the photo
"a train crossing a bridge"                   the clip, at the second the train comes on
"what the warranty says about water damage"   the PDF, at page 3
"sync failed error"                           the screenshot, by the text in it
"hoa don tien nuoc"                           "Hóa đơn tiền nước tháng 9.pdf" (accents are optional)
"SYNC-4412-QX"                                an exact code, wherever it's written, pictures included
```

## A look around

**Say what the picture shows.** No tags, no file names: the words are matched against what's in the photo.

![The search "a lighthouse at dusk" finding two photos of a lighthouse](docs/search.jpg)

**To the page.** A long document is read in pieces, so the result is the page that answers, and it opens there.

![A question about a warranty finding page 3 of a PDF, with the passage marked](docs/page.jpg)

**Words inside pictures count.** Text in screenshots and scans is read by Windows' own OCR, so a code that only
exists in a picture is still found.

![An error code found in the text of a screenshot](docs/words.jpg)

**To the moment.** A video or a recording opens at the second that matched.

![A search for a train crossing a bridge finding a video](docs/video.jpg)

**The map.** Every file is a dot, placed by meaning. Pick one to see what it is and what's most like it, without
leaving the map.

![The map with one file picked and its details beside it](docs/map.jpg)

**A tidier library.** Bursts taken one after another, copies and near-copies, each with a suggestion of which to
keep. Suggestions only: nothing is moved or deleted.

![The tidy-up view suggesting which of two near-identical photos to keep](docs/tidy.jpg)

**From any app.** Ctrl+Shift+Space opens a small panel over whatever you're doing.

![The quick search panel](docs/panel.jpg)

## What it does

**Search**

- **One search for every kind of file.** Pictures, screenshots, PDFs (scans too), Word, Excel, PowerPoint and
  OpenDocument files, text and Markdown, e-books, audio and video. The model puts text, pictures and sound in one
  space, in more than 100 languages, so a search in English can find a note written in Vietnamese.
- **To the page, the passage, the moment.** Long files are read in pieces; a result opens where it matched. A strip
  under a recording or a video shows every place the search matches.
- **Exact words count too.** Names, numbers and codes are matched as written, in file names, document text, and the
  text Windows reads in pictures and scans.
- **Search by example.** Drop or paste a picture, press Tab on a result, or draw a rough sketch, to find what's
  like it.
- **Filters you type.** `kind:video`, `in:Downloads`, `ext:pdf`, `after:2026-10`, `after:30d`, `"exact words"`,
  `-word` to steer away from something, `color:blue` for the main colour of a picture, `subject:left` for where its
  subject sits, and `person:` with a name you've given.
- **Saved searches** stay in the sidebar and say when something new matches.

**People** (off until you turn it on)

- Name a face once, in any photo; from then on typing the name finds that person.
- Or give it a photo and it finds the others with the same face.
- Drag one person onto another to join two groups that are the same person.

**Other ways in**

- **The map**, described above.
- **Albums that make themselves**, gathered from what the photos show.
- **The thread**: from one file, on through the files most like it.
- **Tidy-up and duplicates**: bursts, exact copies, and pictures that are mostly the same (resized, recompressed,
  lightly edited). Each group names the picture to keep and says why in plain words (larger, sharper, less burnt-out
  light, fewer compression marks, largest file, or that there is no clear difference), from measures taken on your
  computer. More pixels count only if they hold more detail (a copy blown up to a larger size does not), and of two
  equal pictures the one that still has its date taken, camera and place is suggested; if the picture suggested has
  lost them and another one still has them, a line says which. You can pick another one; nothing is deleted or moved.
- **Answers in your own words**: a question gets the sentences of your own files that say it, exactly as written, best
  first, each opened at its page or second. Nothing is written by a model, so nothing can be invented; when nothing in
  your files answers well enough, it says so. It uses the search model that is already there: no extra download.
- **Why this was found**: every result says, in plain words, which of your words it has, whether it is close in meaning,
  and which filters it passed.
- **Words spoken in recordings and videos**: a download you ask for; after it, you can search for what was said.
- **Ctrl+K** in the window: every place and action, found by typing.
- **A local search door for your own tools**, off unless you open it (see below).

The interface is in English and Vietnamese.

## Install

```powershell
irm https://effodio.nhaajt.com/install.ps1 | iex
```

Paste it into PowerShell (5.1 or 7). That one command downloads the installer and every model and tool Effodio can use (about 1.5 GB: 1,515,789,203 bytes of
models and tools, with the 14.5 MB installer; less if FFmpeg is already installed), installs it for the current user and opens it ready, with an icon on the desktop and the command `effodio` in new
terminals. For each file it shows what it is, who made it
and under what licence, where it comes from, and a bar with the size, speed and time left; each is checked against the
SHA-256 written into the script before it's used. A download that's cut off goes on where it stopped next time, and
files already here aren't downloaded again. A file that is already there is checked once, and again whenever its size
or time of change differs from the last time. Run it again to update.

On disk it takes at most about 1.9 GB: the 1.52 GB of files, FFmpeg's three programs unpacked from their zip (329 MB), the
speech program unpacked (23 MB) and the app (about 70 MB). The sizes are those of the files in the install list
(`effodio-helper files`) and of the zips' contents.

**Where the files come from.** Effodio's own copy at `effodio.nhaajt.com/models/` when it has the file, else the place its makers
publish it (Hugging Face, GitHub). The app checks the size and SHA-256 of every file whatever its source, so neither has
to be trusted, and either one going away doesn't stop an install. A company can point `EFFODIO_MIRROR` at its own copy.

**Without the internet.** `Effodio_<version>_x64-full-setup.exe` carries the search model, the face models and FFmpeg.
For everything, run `effodio-helper pack <folder> --all` on a connected computer and copy the folder to
`%LOCALAPPDATA%\app.effodio.search\Models\Pack` (or set `EFFODIO_PACK` to it): the app takes its files from there.

Press **Ctrl+Shift+Space** in any app for the search panel.

| Key | What it does |
|---|---|
| ↓ ↑ | Move through the results |
| Enter | Open the result: a PDF at its page, a recording or video at its moment |
| Ctrl+Enter | Show it in Explorer |
| Space | A large preview (once you've moved to a result) |
| Tab | More like this |
| Ctrl+C | Copy the file |
| Ctrl+O | The same search in the window |
| Esc | Clear, then close |

## How it works

```
your folders ─► readers turn files into pictures, text and sound
             ─► EmbeddingGemma 2 on llama.cpp, in a helper process that quits when it's done
             ─► one SQLite file: a vector for every picture, page, passage, video frame and 30 s of sound,
                plus a keyword index of names and text
your words   ─► the model's text part (while you search) ─► nearest vectors + exact words
```

Every piece of a file gets a point with its place in the file. A search scores every point against your words and
puts each on a scale of how far it stands out from the others of its kind, so a photo and a PDF page can be ranked
together; words found in the file add to that. Results that trail far behind the best are folded under "weaker
matches", and a search for something that isn't there says so.

Files are read by Windows itself where it has a reader: its OCR for text in pictures, its PDF renderer for scanned
pages, its codecs for HEIC and RAW. Audio and video go through FFmpeg, running as a separate process.

The index remembers which model and vector version made it, and never mixes them. A test checks that this build's
vectors match stored reference vectors (cosine ≥ 0.999) before anything else is trusted.

## Build

You'll need Rust, Node 20 or later, Python 3, Git and Visual Studio's C++ build tools.

```bat
git clone --depth 1 --branch b11461 https://github.com/ggml-org/llama.cpp vendor\llama.cpp
python -m venv vendor\tools-venv && vendor\tools-venv\Scripts\pip install cmake ninja
scripts\build-llama.cmd cpu
cargo test --release
pwsh scripts\package.ps1          # -Full: with the search model, the face models and FFmpeg inside
```

The installer lands in `target\release\bundle\nsis`. It installs for the current user, with no administrator
rights. It isn't signed, so Windows asks before running it: More info, then Run anyway.

To work on it: `cargo build -p effodio-helper`, then `cd app && npx tauri dev`.

**FFmpeg.** Recordings and videos need `ffmpeg` and `ffprobe` on the PATH or beside `effodio.exe`
(`winget install Gyan.FFmpeg`). Without them everything else still works, and Settings says so.

**Graphics card.** The app runs the model on the processor unless a GPU build of llama.cpp is beside it and the speed
check finds it faster with the same vectors. To build one, install the Vulkan SDK (or run
`scripts\build-vulkan-deps.cmd`, which builds what's needed from source), then `scripts\build-llama.cmd vulkan` and
`pwsh scripts\package.ps1 -Flavor vulkan`.

## The local search door

Off by default. Switched on in Settings, it lets other programs on the same computer search the index:

```sh
curl -H "Authorization: Bearer <token>" "http://127.0.0.1:47600/search?q=lighthouse+at+dusk&limit=5"
```

After that: only this computer can reach it (it listens on 127.0.0.1, never on the network); every request needs the
token from Settings (a token works for 90 days, then Settings offers a new one; a token made by an older version, which
has no date, gets the date it is first seen and ends 90 days after); it answers `GET /search` and `GET /status` and nothing
else; it can't change or read your files. `/search` returns the path of each file, the place in it and the words around the
match, and nothing else Effodio knows about the file; `/status` says only that the door is open.

What `/search` gives is what the assistants' door gives (see below), no more: only files in the folders you gave to an
assistant that is switched on, only files that were looked at for private data and had nothing, and the text that is about
to leave is looked at once more on its way out. A file that may hold private data, or that Effodio could not look at, is
left out, and the answer says that something was held back (`"held_back"`). With no folder given to an assistant the
door gives nothing. Settings says the same in plain words next to the switch.

## Checking it

```sh
pwsh scripts\check.ps1                   # all of it at once: formatting, lints, tests, the interface's types and build
cargo test --release                     # the engine, and the vectors against their reference
python scripts/eval.py evals/testbed.json   # how often the right file comes first
python scripts/smoke.py                  # everything the app asks of the helper
```

`EFFODIO_HOME` points all three (and the app) at another data folder, so a test index never touches yours.

## Where things are

| | |
|---|---|
| `crates/embed` | The model on llama.cpp: text, pictures and sound into vectors |
| `crates/core` | Rules, readers, the index, the search |
| `crates/faces` | Finding faces in photos and telling them apart |
| `crates/helper` | The helper process: indexing, searching, the speed check, the model download |
| `app/src-tauri` | The app: tray, shortcut, windows (`windows.rs`), indexing runs and the folder watcher (`indexing.rs`), what the interface may ask (`commands.rs`, with the paths it may use in `paths.rs`), the local door (`door.rs`) |
| `app/src` | The interface |
| `docs` | The pictures in this file |
| `site` | The website and the install script (`pwsh scripts\site.ps1 -Deploy` publishes them with the installer) |

Your data is in `%LOCALAPPDATA%\app.effodio.search`: the model, the index, the settings and a cache of thumbnails.
Uninstalling with "Delete the application data" ticked removes it.

## Exposed: private data lying open

Effodio looks in your own files, on this computer, for things that look like private data and lists where they are:
card numbers, bank account numbers (IBAN), US social security numbers, Vietnamese ID numbers, keys and tokens, private key
files, seed phrases and passwords in notes. The rules are fixed (checksums, shapes, and words nearby); nothing is
learned and nothing leaves the computer. A finding says what a place looks like and where, never that it is certain.

- The value is not stored anywhere: not in the index, a log, a file name or a picture. It is read again from the file
  when you press Show, and hidden again after 30 seconds, or when you leave the page or the window.
- Nothing is changed by itself. You can show the file in its folder, mark a place "not a problem" (remembered while the
  file stays the same), or move that one file to the Recycle Bin after a question. If the file changed or moved since
  it was found, nothing is done. The file only goes to the Recycle Bin if Windows says it will be recycled and the bin
  then holds it. On a network drive, a stick, a drive with the bin switched off, or when the bin cannot take it,
  nothing is touched and the page says so; the file stays where it is.
- It reads the text Effodio already reads (documents, PDF text, text in pictures, and the words said in recordings and
  videos once they are written down). A file can be in one of three states: looked at and clean, looked at and with
  findings, or not known, with the reason (a recording not listened to yet or that FFmpeg could not read, a picture whose words were not read, a file that
  could not be read or that another program holds open). Only "clean" opens a door: files that are not known are never
  handed to an assistant or to the local door. Looking again at a file that cannot be read keeps what was known about it.
  Words that Windows reads from the scanned pages of a PDF are looked at only when they are about to leave (the last gate
  below), not in the list.
- Measured, per kind, on a generated corpus with hard negatives: docs/BENCHMARK.md. Real files are messier than a
  generated corpus; the numbers say how the rules behave, not how many of your own secrets they find.

## Assistants, with your permission

In the window: Settings > Assistants. Before the button there is a plain sentence of what the assistant will be able to
read and until which day. The key is shown once, with the settings text to copy into the other program; it is cleared
from the page when you press "I have copied it" or leave the page. Effodio never writes to another program's settings.
The list shows each assistant with a switch, the days left, and its record ("asked ..., got 2 files"), which can be
emptied. Two assistants cannot share a name, so the record tells them apart.

An assistant (an AI program, a script) can be allowed to read some of your files through a local server that speaks the
Model Context Protocol over standard input and output. It is off until you add one:

```
effodio-helper assistant add --name "Reader" --folder "D:\Notes\Garden" --days 30
```

It prints an id and a secret once. The assistant's program is started as `effodio-helper mcp --assistant <id>` with the
secret in the environment variable `EFFODIO_ASSISTANT_SECRET`. `assistant list`, `off`, `on`, `remove`, `log` and
`clear-log` manage it. What can reach what:

- The assistant can reach: the text of the files inside the folders you named for it, found through Effodio's index.
  Read-only. Three tools (search, read, list), fixed descriptions, answers cut to a few thousand characters, at most 30
  requests a minute. File text comes back marked as untrusted data.
- It cannot reach: any other folder, however the path is written (links, junctions, `..`, other letter case, short names,
  Unicode forms, `\\?\` and share paths, alternate streams, device names, hard links to files outside); files with an
  Exposed finding or not yet looked at; folders left out of the index. A refusal is always the same sentence, so
  nothing tells a missing file from one outside the grant. The path is judged on the real path at the moment of reading.
- The last gate: whatever the record says about a file, the very text that is about to go to the assistant (an excerpt, a
  page of a file, a file name) is looked at for private data once more; a hit stays here and the answer says that
  something was held back.
- Switching an assistant off, removing it, or reaching its end date stops it at its very next request, also in the middle
  of a connection. The secret is stored only as a hash. No network port is opened. The limit on requests is counted in the
  index for each assistant, so starting the door again, or emptying the log, does not start the count again.
- The log of what it asked and which files it got is kept in the locked index for at least 30 days and can be emptied.
  Requests that are turned away one after another are one line in it, so they cannot push out what was given.
- Not covered: a program that runs as you can read your disk without asking Effodio. The grant limits what an
  assistant gets by asking this server, nothing more.
- Tested with the official MCP client library for Python over standard input and output (`bench/assistants_matrix.py`).

## Hostile or broken files: the reader process

A PDF, a Word file, a picture or an archive can be made to crash or hang the program that opens it. Effodio therefore does
not open them in the program that holds your index. Every file of these kinds is read by a small separate process
(`effodio-helper reader`, started by the helper), which is sent the bytes of one file at a time and sends back its text or
its pixels through a pipe, every length checked. As built:

- It may: read the bytes it is sent, and answer. It is held to 3 GB of memory and to a time that grows with the file
  (20 seconds and 2 more for each MB, 2 minutes at most); it ends when the program that started it ends.
- It may not: open any file of yours (it is given none: the helper program and its libraries, which it needs to start, are
  the only files of the user's it can open), write any file, use the network (not even this computer's own address), start another program, use
  the clipboard or the desktop, or see the key or the index. It runs in a Windows AppContainer inside a job object; the
  rights that let it start (read and run the helper program and its libraries) are given when it starts and taken away when
  it ends.
- When it dies or is ended (a stack overflow, a crash, running too long, using too much memory) the file is marked "could
  not be read" with the reason in plain words, it is not tried again until it changes, and the next file goes to a new
  reader. A file that ended a reader gets one more try alone in a new one, in case the one before had used up the memory.
- Pictures in formats only Windows has a codec for (HEIC, AVIF, RAW and the like), the pages of a scanned PDF drawn as
  pictures, and the words Windows reads in them, are done by the reader as well, in the same container. Tried with an AVIF
  picture, a PDF page and the words in both; a HEIC or a camera RAW file takes the same path but was not tried with a file.
- If the helper itself dies on a file anyway, the file is marked before it is started and the mark is found by the next run:
  that file is marked "could not be read" with the reason, left alone until it changes, and the files after it are read.
- Not covered: FFmpeg, ffprobe and the speech program run as separate processes of their own, but not in the container: they
  have to open the file itself and seek in it (a video with its index at the end cannot be read from a pipe: measured, 0 of
  1,500 frames were read), and putting them in the container would mean changing the permissions on your video files. Windows' text
  reading and page drawing for the previews in the window, and "look again" on a file, also still run in the helper.

## Files that are moved

A file that is gone and a new one with the same size, modified time and kind, one to one with no other like it, are taken
for the same file moved: its row, with the faces you named, the words read and the vectors, only changes its place. A
renamed folder of thousands of pictures is not read again. When there is any doubt (two files alike), the old row goes and
the new file is read, as before.

## Privacy

Effodio works on your computer and keeps what it learns there.

- **Your files stay put.** Reading, indexing and searching all happen on your machine. Nothing you index is
  uploaded, and there is no account and no telemetry.
- **It stays out of the way.** Indexing rests by itself while a full-screen program or a presentation has the screen,
  while battery saver is on, and while other programs use most of the processor, and goes on when that ends. It only
  asks Windows for those states; it never looks at window titles or at what you play.
- **What Effodio keeps is locked on the disk.** The index (names of your files, the words and pictures read from
  them, the vectors), its copies, your settings and the pictures it keeps for speed are encrypted with a random key.
  The key is stored wrapped by Windows for your account only (DPAPI); there is no password to remember. See
  [what is locked](#what-is-locked-and-what-is-not) below, and what that does and does not protect you from.
- **Faces are off until you turn them on.** With People on, Effodio finds the faces in your photos and keeps a
  short description of each in the index beside the files, on this computer only, so that a name you give once
  finds that person again. "Forget every face" in People deletes all of it, names included. If you share your
  computer or your index, the people in your photos are in it too: turn it on only where that's fine.
- **Answers and spoken words run locally.** The answers come from the search model that is already installed; the speech
  model is a download you ask for. After that, questions, answers and transcripts never leave the machine.
- **When it does go online.** To download the models and tools (from Effodio's own copy, or Hugging Face and GitHub), and
  once at start to ask effodio.nhaajt.com for the latest version number, which sends nothing about you and can be
  switched off in Settings. The local door for other tools is off by default, listens on this computer only and
  needs a token.
- **Feedback is yours to send.** The form on the website sends only what you type into it.

### What is locked, and what is not

**Protected against:** a stolen or copied disk or laptop; another Windows account on this computer; a backup, a cloud
sync or a disk image of Effodio's folder (`%LOCALAPPDATA%\\app.effodio.search`) that ends up somewhere else, because the
key only opens on your account on your computer.

**Not protected against:** a program that runs as you. Windows gives it the same key it gives Effodio. This is true of
every program that keeps a key for you without asking you for a password, and it is the honest limit of this lock.
The files in your folders are not touched or locked: Effodio only locks what it keeps itself.

**Windows Hello (off by default, Settings, Privacy).** With it on, the key can't be unwrapped at all without your face,
fingerprint or PIN, not even by a program running as you while Effodio is closed. While Effodio is open the key is in
its memory, so a program that can read that memory still gets it. I could test the wrapping, but not the prompt itself,
which needs a person at the computer.

**If the key is lost** (a Windows account that was reset or removed, a copy of the folder moved to another
computer): Effodio says so and nothing is deleted. The index only holds what was read from your files, so *Read my
files again* makes it again; the old locked files are kept in a folder beside it. What cannot be made again is what you
made by hand: the names you gave people, your saved searches and your settings. *Settings, Privacy, Save to a file*
writes them to one file locked by a passphrase you choose (Argon2id, then ChaCha20-Poly1305), which opens on any
computer. Keep it somewhere safe; without the passphrase nobody can read it, including you.

**Updating from an index in the clear (0.5 and earlier).** The first start of this version locks the index in place: a
locked copy is written, read back and compared table by table with the original, and only then does it replace it. A stop
at any step (power cut, Task Manager) is picked up at the next start, and the original is never removed before the copy
has been proven. If the disk lacks room for the copy, nothing changes and the start says how much room is needed. After
it succeeds the plain file is overwritten with zeros and deleted. Solid-state disks, Windows' file history, restore
points and cloud sync may still hold older copies of the old file in places no program can reach, and a program cannot
promise otherwise; to be sure, encrypt the whole drive (BitLocker) and clear the old version's backups.

| File (under Effodio's folder) | What it holds | Locked? |
|---|---|---|
| `index.db`, `index.db-wal`, `index.db-shm` | file names, words, vectors, face descriptions, people's names, saved searches | Yes, SQLCipher (AES-256 with a per-page check), key in memory only; no temporary files are made (sorting stays in memory) |
| `Backups\index-1..3.db` | daily copies of the index | Yes, the same key, page for page |
| `Backups\damaged-*.db` | a damaged index, kept for you | Yes, it was locked when it was made |
| `key.bin` | the key | Wrapped by Windows for your account (and for Windows Hello when on) |
| `config.json` | folders chosen, rules, hotkey, the door's token (the settings you had before your last change are kept beside it as `config.json.previous`, and used, with a note in the window and the local door switched off, if it cannot be read) | Yes, wrapped by Windows for your account |
| `Cache\thumbs`, `faces`, `pages`, `frames` | pictures cut from your files | Yes, each file ChaCha20-Poly1305 under a key made from the main one; the window gets them through the app, not as files |
| `Cache\work` | a recording as sound, for the few minutes another program needs it | **No**: those programs can only read a plain file. Zeroed and deleted right after, and anything a stop left behind is removed at the next start |
| `Cache\examples` | a picture you dropped to search by | **No**: the search reads it as a file; removed at the next start after 10 minutes |
| `speed.json` | seconds per picture on your processor and graphics card | No: nothing of yours in it |
| `Models\*` and `verified.json` | the models and tools, their checksums | No: downloads, nothing of yours in them |
| The window's own data (`EBWebView`) | the web view's settings; Effodio keeps no history or search words in it | No: not Effodio's, and nothing private is put in it |

What the person typed into the window is not saved anywhere. The proof is `bench/planted.py`: it plants words in files,
in a folder's name, in a saved search and in the door's token, reads them, and searches the raw bytes of everything on
disk (and the temporary folder) while Effodio is running, after it was ended without warning, and after it started again.

It's built on [EmbeddingGemma 2](https://huggingface.co/google/embeddinggemma-2) by Google DeepMind,
[llama.cpp](https://github.com/ggml-org/llama.cpp) (MIT), [Tauri](https://tauri.app) (MIT or Apache 2.0) and
[SQLite](https://sqlite.org) with [SQLCipher](https://www.zetetic.net/sqlcipher/) and [AWS-LC](https://github.com/aws/aws-lc). Their notices are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Effodio isn't affiliated with Google or Microsoft.

## License

MIT
