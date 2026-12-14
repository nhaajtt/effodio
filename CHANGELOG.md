# Changes

## Unreleased

**Trust**
- `in:` names whole folders: `in:downloads` no longer finds files in `old-downloads` or `downloads2`.
- Copies of pictures: no limit of 20,000 pictures any more, and the time no longer grows with the square of the
  number of pictures. Files over 256 MB are told apart by size and by their first and last bytes, and read whole
  only when another file looks the same.
- A model file that already has its final name is no longer taken for the right one: its SHA-256 is worked out once,
  remembered with its size and time of change, and worked out again when either changes. A wrong one is replaced.
- Pictures kept for speed (thumbnails, faces, video frames, pages) are written whole or not at all, and one cut short
  by a crash is made again.
- The index is checked each time it is opened for long work, copied once a day (the last three copies are kept in
  `Backups`), and put back from a copy, with a message, when it is found damaged. The damaged file is kept.
- Changing the model of an existing index is one step: a stop in the middle changes nothing.
- The search door's token stops working after 90 days; Settings says so and makes a new one. The door no longer ends
  the app on an odd connection.
- Spoken words: silence, hiss and music give no invented words any more (Whisper's own speech finder, Silero VAD, a
  885 KB download that arrives with the speech kit and is fetched by kits already installed).
- A word made only of a space, or a capital sharp s, is handled the same way in a search and in the index.

**Measuring**
- Baseline of 0.5.0 on the benchmark corpus (200 files, 584 queries with an answer, 24 without; processor only, this
  PC): recall@1 97.6%, recall@10 100%, MRR 0.985; sentences in the other language than the document 92.7% at the
  first place; a search takes 19 ms at the median and 27 ms at the 95th percentile; the helper peaks at 275 MB; 11 of
  the 24 questions with no answer still got a strong result. This version gives the same numbers.
- Search on synthetic vectors (768 numbers each, three segments to a file): 10,000 segments load at once and gain 18 MB
  with a search at 3 ms; 100,000 gain 160 MB, 33 ms; 500,000 take 2.3 s to load, gain 781 MB, 158 ms. A search that
  also has a word found in every segment takes 252 ms at 100,000 and 1.2 s at 500,000; a rare word costs nothing extra.
- `bench/`: a generated corpus (no private or third-party files) with 608 queries in English and Vietnamese, and the
  commands that report recall, MRR, speed and memory; `cargo run --release -p effodio-core --example scale` does the
  same for 10,000 to 500,000 segments. A small version without the model runs in CI.
- Tests: property tests for the readers and parsers, a test that ends the index writer at random moments, a test that
  opens an index made by 0.5.0, and fuzz targets for each reader, the query parser and the door's request parser.

## 0.5.0

**A new look**
- The window is now the space your files are in: the newest in front, the rest behind it, further back the older they
  are. Scroll to go back in time; what you search for flies out of it.
- Your own pictures are there seconds after you choose a folder, before they've been read.
- The map shows the files themselves beside what they resemble, with the names of its parts; come closer, drag, or
  point at one to see what it belongs with.
- Results are a wall of pictures, the best the largest, with everything about the chosen file beside it.
- Copies are part of tidying up, with what each group takes on disk and which of a burst to keep.
- The first launch, the panel, the settings, the people, the albums and the answers follow the same plain, flat look,
  light and dark. The window is solid: no blur behind it any more.
- The app speaks English unless you choose Vietnamese, on the first page or in the settings.

## 0.4.1

- Every library is up to date; this closes three reports against serde_json, which reads the settings and the
  answers of the local door.

## 0.4.0

- One command installs the app with every model and FFmpeg, each checked; a cut-off download goes on where it stopped.
- `effodio` opens the app from any terminal: the installer puts its folder on your PATH, the uninstaller takes it off.
- New app icon: a periodic-table tile for element Ef, Effodio.

**Safer**
- The interface may only open, show, copy or read files in the chosen folders, the app's own folder, or files you
  picked or dropped; network paths and programs are refused, and only the kinds of file Effodio reads are opened.
- ffmpeg reads local files only, even an older one on the PATH.
- Downloads give up when a connection stalls and never read past their known size.
- The watcher no longer reads files reached through links, junctions or hidden folders.
- The local door lets go of its port when closed (changing its token no longer leaves it dead) and answers eight
  requests at a time.

**Sturdier**
- A damaged settings file no longer empties the index; it's kept as `config.json.unreadable`.
- A chosen folder that can't be listed for a moment keeps its files, as an unplugged drive does.
- A malformed RTF file, an HTML page full of `&`, or an Office or EPUB file that unpacks to gigabytes no longer stops
  or stalls indexing.
- A search helper that quits no longer fails a search already sent to the next one.
- Views stop listening when you leave them; the shortcut recorder lets go of the keyboard; the large preview hands the
  focus back when it closes; the result lists have names for screen readers.

**Website**
- The feedback form's server reads at most its limit, and answers bad input with an error instead of failing.

## 0.3.5

The release this list starts from.
