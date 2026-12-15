# What leaves Effodio, and what a file can do to it

## The doors

Two doors let a program that is not Effodio's window ask for the text of your files. Both are off until you switch them on.

| | Assistants' door (MCP) | Local search door (HTTP) |
|---|---|---|
| How | `effodio-helper mcp --assistant <id>` over standard input and output | `http://127.0.0.1:<port>`, a token with every request |
| Reaches | the folders given to that assistant | the folders given to any assistant that is switched on, nothing if there is none |
| Gives | search, read, list: text, read-only | `/search` and `/status`: paths, excerpts, places |
| Ends | on the assistant's end date, or when you switch it off | after 90 days (a token with no date gets today's date when first seen), or when you switch it off |
| Limit | the assistant's requests a minute, counted from the kept record (restarting does not reset it) | the same folders and the same gate |

Both use one gate. A file opens a door only if Effodio looked at it for private data and found nothing ("clean").
A file with findings, and a file Effodio could not look at, are left out: a recording whose words are not written down yet,
a picture whose words were not read, a file that could not be opened, a file another program holds. Looking again at a
file that cannot be read keeps what was known about it.

The last gate: the very text that is about to leave (an excerpt, a page, a name) is looked at once more, whatever the record
says. If it holds a card number, a key, a password or the like, the text stays and the answer says something was held back.

Not covered: a program that runs as you can read your disk without asking Effodio. The doors limit what a program gets by
asking Effodio.

## The reader process

A PDF, Word or other document, or a picture can be made to crash, hang or eat all the memory of the program that opens it.
Effodio opens them in a process of its own, `effodio-helper reader`:

- It is sent the bytes of one file at a time and answers with text or pixels, every length checked. It is given no file and
  no folder.
- It runs in a Windows AppContainer without any capability: no network (not even this computer's own address), no right to
  open or write your files, no other program to start, no desktop or clipboard. It cannot see the key or the index.
- It is held to 3 GB of memory and a time that grows with the file (20 seconds and 2 more for each MB, at most 2 minutes). It
  ends when the program that started it ends.
- When it ends before it answers, the file is marked "could not be read" with the reason in plain words, and is not tried
  again until it changes. The next file goes to a new reader. A file that ended a reader is tried once more, alone, in a new
  one.
- To start, it needs to read and run the helper program and its libraries. That right is given when it starts. `effodio-helper
  reader-forget` takes it, and the container, away (the uninstaller runs it).

Pictures in formats only Windows has a codec for (HEIC, AVIF, RAW and the like), the pages of a scanned PDF drawn as
pictures, and the words Windows reads in them, are done by the reader too. A test ends the reader in exactly those requests and
checks that the file is left out rather than opened by the helper; another test reads an AVIF picture, a PDF page and the
words in them in the real container. A HEIC or camera RAW file takes the same path (Windows' own decoder, handed the bytes), but
was not tried with a file of those kinds.

If the helper process itself dies on a file (a decoder that crashes in it, the model, memory that runs out), the file is
marked before it is started, and the next run finds the mark: that file is marked "could not be read" with the reason, is left
alone until it changes, and the files after it are read. The same goes for the face search (a mark for each picture in the
batch it was on; when the run died on several, each is tried alone first) and for speech (one file at a time).

What cannot go in the container, and why:

- FFmpeg, ffprobe and the speech program run as separate processes, so a crash in them does not end the helper, and FFmpeg is
  told to open nothing but local files. They are not in the AppContainer: they have to open the file themselves and seek in
  it. Fed the file through a pipe instead, FFmpeg read 0 frames of a 1.5 MB MP4 whose index is at its end (the way FFmpeg
  writes one by default). Giving a container the right to read the file would change the permissions of your own files, which
  Effodio does not do.
- The pictures for the previews in the window (a page of a PDF, a frame of a video) and "look again" on a file read the file
  in the helper.

Words read from scanned PDF pages are looked at only by the last gate, not in the list of findings.
