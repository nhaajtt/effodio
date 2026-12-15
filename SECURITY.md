# Reporting a security problem

Please do not open a public issue. Write through the form at [effodio.nhaajt.com](https://effodio.nhaajt.com/#feedback), say
"security" in the first line, and leave a way to reach you. Say what you did, what happened, and the version (Settings, at the
bottom). A file that shows the problem helps; do not send one with private data in it.

Only the latest version is mended. To update, run the install command again.

What Effodio protects against, and what it does not, is in [docs/SAFETY.md](docs/SAFETY.md) and
[docs/PRIVACY.md](docs/PRIVACY.md). These in particular are worth a report:

- a file that reaches anything outside its reader process;
- an assistant or the local door that gets text from a folder it was not given, or a file with private data in it;
- private data, a file name or a key that Effodio leaves readable on the disk where docs/PRIVACY.md says it is locked.
