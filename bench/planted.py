"""Plants words in the files, in a folder name, in a saved search and in the door's token, lets Effodio read them, and
searches the raw bytes of every file it wrote (and the temporary folder) for them: while it runs, after it is ended
without warning, and after it starts again. Also looks for a readable JPEG or PNG anywhere in its folder.

    python bench/planted.py <work> <effodio-helper.exe> --models <folder>

<work> is an empty folder this script fills. Nothing outside it (and the temporary folder, searched only) is touched.
Exit status 1 when anything planted is found.
"""

import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

WORDS = {
    "lease": "Zanzibar-lease-8841",
    "invoice": "Quillfeather-invoice-3307",
    "note": "Marigold-diagnosis-5520",
    "search": "Peppercorn-collection-6614",
    "token": "doortoken-Wolfsbane-0042-abcdefghijklmnop",
}
FOLDER = "Taxes-Hollyhock-2025"
NEEDLES = list(WORDS.values()) + ["Hollyhock"]


def needles():
    out = []
    for word in NEEDLES:
        out.append(word.encode("utf-8"))
        out.append(word.encode("utf-16-le"))
    return out


def scan(folder, label, report, signatures=True):
    """Every file under folder, whole, for the planted words (UTF-8 and UTF-16) and for picture signatures."""
    hits, readable, count, size = [], [], 0, 0
    for path in Path(folder).rglob("*"):
        if not path.is_file():
            continue
        try:
            if path.stat().st_size > 256 << 20:
                continue
            data = path.read_bytes()
        except OSError:
            continue
        count += 1
        size += len(data)
        if any(n in data for n in needles()):
            hits.append(str(path))
        if signatures and (b"\xff\xd8\xff" in data[:4096] or data.startswith(b"\x89PNG")):
            readable.append(str(path))
    report.append({"when": label, "folder": str(folder), "files": count, "bytes": size, "planted_found_in": hits,
                   "readable_pictures_in": readable})
    return not hits and not readable


def main():
    args = sys.argv[1:]
    models = args[args.index("--models") + 1]
    work, helper = Path(args[0]).resolve(), str(Path(args[1]).resolve())
    assert not any(work.iterdir()) if work.exists() else True, "the work folder must be empty"
    files, home = work / "files" / FOLDER, work / "home"
    files.mkdir(parents=True)
    home.mkdir()
    (files / "lease.txt").write_text(f"The lease allows pets. Reference {WORDS['lease']}. Deposit two hundred dollars.\n" * 3, encoding="utf-8")
    (files / "invoice.md").write_text(f"# Invoice\nThe plumber's invoice {WORDS['invoice']} is for the kitchen sink.\n" * 3, encoding="utf-8")
    (files / "note.txt").write_text(f"Doctor's note {WORDS['note']}: rest for two days, plenty of water.\n" * 3, encoding="utf-8")
    config = {"roots": [{"path": str(work / "files"), "exclude": []}], "device": "cpu", "ocr": False, "faces": False,
              "speech": False, "updates": False, "setup_done": True, "language": "en",
              "door": {"enabled": True, "port": 47123, "token": WORDS["token"], "token_made": int(time.time())}}
    (home / "config.json").write_text(json.dumps(config), encoding="utf-8")  # as 0.5.0 wrote it: in the clear
    env = dict(os.environ, EFFODIO_HOME=str(home), EFFODIO_MODELS=models)
    report, ok = [], True
    temp = Path(tempfile.gettempdir())

    scan(home, "before the first start (the settings are plain on purpose, as 0.5.0 left them)", report, False)
    # The first start reads the plain settings and locks them.
    started = subprocess.run([helper, "status"], env=env, capture_output=True, encoding="utf-8")
    report.append({"when": "status", "exit": started.returncode})
    first = subprocess.run([helper, "index", "--detached"], env=env, capture_output=True, encoding="utf-8")
    report.append({"when": "index finished", "exit": first.returncode, "tail": first.stdout[-200:]})
    ok &= scan(work / "home", "closed, after reading the files", report)

    # Running: searches, a saved search, and a look at the files while the helper has the index open.
    process = subprocess.Popen([helper, "serve"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               stderr=subprocess.DEVNULL, encoding="utf-8")
    try:
        json.loads(process.stdout.readline())
        for number, request in enumerate([
            {"op": "search", "q": "plumber invoice for the kitchen sink", "limit": 10},
            {"op": "search", "q": "doctor note rest for two days", "limit": 10},
            {"op": "collection_add", "name": WORDS["search"], "q": "lease pets deposit"},
            {"op": "search", "q": "lease pets deposit", "limit": 10},
        ]):
            process.stdin.write(json.dumps(dict(request, id=number)) + "\n")
            process.stdin.flush()
            answer = json.loads(process.stdout.readline())
            assert answer["ok"], answer
        found = answer["result"]["hits"]
        report.append({"when": "search while open", "hits": len(found), "top": found[0]["path"].split("\\")[-1] if found else None})
        ok &= scan(home, "open, searched", report)
        ok &= scan(temp, "temporary folder, open", report, False)
        # Ended without warning.
        subprocess.run(["taskkill", "/F", "/PID", str(process.pid)], capture_output=True)
        process.wait(10)
        ok &= scan(home, "after the helper was ended without warning", report)
    finally:
        process.kill()

    # Ended in the middle of reading: more files, the helper killed a moment after it starts.
    for n in range(40):
        (files / f"more-{n}.txt").write_text(f"Another page about {WORDS['lease']} number {n}. " * 80, encoding="utf-8")
    run = subprocess.Popen([helper, "index"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(2.5)
    subprocess.run(["taskkill", "/F", "/PID", str(run.pid)], capture_output=True)
    run.wait(10)
    ok &= scan(home, "after the indexer was ended in the middle", report)
    again = subprocess.run([helper, "index", "--detached"], env=env, capture_output=True, encoding="utf-8")
    report.append({"when": "index again", "exit": again.returncode})
    check = subprocess.run([helper, "search", "plumber invoice kitchen sink"], env=env, capture_output=True, encoding="utf-8")
    report.append({"when": "search after the end", "exit": check.returncode, "found": WORDS["invoice"] not in check.stdout and "invoice.md" in check.stdout})
    ok &= scan(home, "closed again", report)
    ok &= scan(temp, "temporary folder, closed", report, False)
    print(json.dumps(report, indent=1))
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
