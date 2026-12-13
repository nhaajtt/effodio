# Changes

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
