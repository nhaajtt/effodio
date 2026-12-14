"""Plants private-looking values (a card number, a social security number, a token, a seed phrase, a password, an IBAN)
in made-up files, lets Effodio look at them, shows one of them on request, and searches the raw bytes of everything it
wrote (its folder, the temporary folder, crash dumps) and everything it printed for those values: while it runs, after
it is ended without warning, and after it starts again. The only place a value may appear is the answer to a reveal.

    python -I bench/exposed_planted.py <work> <effodio-helper.exe> --models <folder>

<work> is an empty folder this script fills. Exit status 1 when anything planted is found where it must not be.
"""

import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

VALUES = {
    "card": "4539 1488 0343 6467",
    "ssn": "536-90-4399",
    "key": "ghp_Wq3nT8vLx2RkB7sYd4PzJm9HcF5uAe6GoXiN",
    "seed": "ozone drill grab fiber curtain grace pudding thank cruise elder eight picnic",
    "password": "Quartzite-Lantern-7791",
    "iban": "DE02 1203 0000 0000 2020 51",
}
PARTS = ["4539 1488 0343 6467", "4539148803436467", "0343 6467", "536-90-4399", "536904399", "ghp_Wq3nT8vLx2Rk", "9HcF5uAe6GoXiN",
         "ozone drill grab", "pudding thank cruise", "Quartzite-Lantern", "Lantern-7791", "DE02 1203 0000", "DE02120300000000202051", "2020 51"]
FILES = {
    "wallet-notes.txt": f"Wallet backup, keep safe.\nseed: {VALUES['seed']}\nThat is all for the wallet.\n",
    "bank.txt": f"Bank details\nIBAN: {VALUES['iban']}\nmy visa card: {VALUES['card']} exp 11/28\nssn: {VALUES['ssn']}\n",
    "dev.txt": f"deploy notes\nexport GITHUB_TOKEN={VALUES['key']}\nwifi password: {VALUES['password']}\n",
}


def needles():
    out = []
    for word in PARTS + list(VALUES.values()):
        out.append(word.encode("utf-8"))
        out.append(word.encode("utf-16-le"))
    return out


def scan(folder, label, report, extra=()):
    # the work folder of the tool that runs this script holds what the script printed, so it is left out of the temp scan
    hits, count, size = [], 0, 0
    wanted = needles()
    for path in Path(folder).rglob("*"):
        if "\\temp\\claude\\" in str(path).lower():
            continue
        try:
            if not path.is_file() or path.stat().st_size > 256 << 20:
                continue
            data = path.read_bytes()
        except OSError:
            continue
        count += 1
        size += len(data)
        if any(n in data for n in wanted):
            hits.append(str(path))
    report.append({"when": label, "files": count, "bytes": size, "planted_found_in": hits})
    return not hits


def clean(text):
    return not any(n.decode("utf-8", "ignore") in text for n in needles() if n and b"\x00" not in n)


def main():
    args = sys.argv[1:]
    models = args[args.index("--models") + 1]
    work, helper = Path(args[0]).resolve(), str(Path(args[1]).resolve())
    assert not any(work.iterdir()) if work.exists() else True, "the work folder must be empty"
    files, home = work / "files", work / "home"
    files.mkdir(parents=True)
    home.mkdir()
    for name, text in FILES.items():
        (files / name).write_text(text, encoding="utf-8")
    (home / "config.json").write_text(json.dumps({"roots": [{"path": str(files), "exclude": []}], "device": "cpu", "ocr": False,
        "faces": False, "speech": False, "updates": False, "setup_done": True, "language": "en"}), encoding="utf-8")
    env = dict(os.environ, EFFODIO_HOME=str(home), EFFODIO_MODELS=models)
    report, ok = [], True
    temp = Path(tempfile.gettempdir())
    dumps = Path(os.environ.get("LOCALAPPDATA", "")) / "CrashDumps"

    run = subprocess.run([helper, "index", "--detached"], env=env, capture_output=True, encoding="utf-8")
    quiet = clean(run.stdout) and clean(run.stderr)
    report.append({"when": "index finished", "exit": run.returncode, "values_in_its_output": not quiet})
    ok &= quiet and run.returncode == 0
    ok &= scan(home, "closed, after looking at the files", report)

    process = subprocess.Popen([helper, "serve"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8")
    counter = 0

    def ask(request):
        nonlocal counter
        counter += 1
        process.stdin.write(json.dumps(dict(request, id=counter)) + "\n")
        process.stdin.flush()
        line = process.stdout.readline()
        return line, json.loads(line)

    try:
        json.loads(process.stdout.readline())
        line, listed = ask({"op": "exposed_list"})
        rows = listed["result"]["rows"]
        kinds = sorted({r["kind"] for r in rows})
        report.append({"when": "list", "kinds_found": kinds, "rows": len(rows), "values_in_the_list": not clean(line)})
        ok &= clean(line) and {"card", "ssn", "key", "seed", "password", "iban"} <= set(kinds)
        search_line, _ = ask({"op": "search", "q": "wallet backup", "limit": 5})
        ok &= scan(home, "open, listed", report)
        ok &= scan(temp, "temporary folder, open", report)
        # One value is shown on request, and only then.
        card = next(r for r in rows if r["kind"] == "card")
        line, shown = ask({"op": "exposed_reveal", "finding": card["id"]})
        report.append({"when": "reveal", "shown": shown["result"].get("value") == VALUES["card"], "answer": list(shown["result"]), "row": card["path"].split("\\")[-1], "got": shown["result"].get("value"), "id": card["id"]})
        ok &= shown["result"].get("value") == VALUES["card"]
        ok &= scan(home, "open, after a value was shown", report)
        ok &= scan(temp, "temporary folder, after a value was shown", report)
        subprocess.run(["taskkill", "/F", "/PID", str(process.pid)], capture_output=True)
        process.wait(10)
        errors = process.stderr.read()
        report.append({"when": "its error output", "values_in_it": not clean(errors)})
        ok &= clean(errors)
        ok &= scan(home, "after the helper was ended without warning", report)
    finally:
        process.kill()
    ok &= scan(temp, "temporary folder, after the end", report)
    if dumps.exists():
        ok &= scan(dumps, "crash dumps folder", report)
    # Looked at again after an index that was ended in the middle.
    for n in range(30):
        (files / f"more-{n}.txt").write_text(f"Another page {n} about the garden. " * 60 + f"\nmy visa card: {VALUES['card']}\n", encoding="utf-8")
    cut = subprocess.Popen([helper, "index"], env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    time.sleep(2.0)
    subprocess.run(["taskkill", "/F", "/PID", str(cut.pid)], capture_output=True)
    out, err = cut.communicate(timeout=20)
    ok &= clean(out.decode("utf-8", "ignore")) and clean(err.decode("utf-8", "ignore"))
    ok &= scan(home, "after the indexer was ended in the middle", report)
    again = subprocess.run([helper, "index", "--detached"], env=env, capture_output=True, encoding="utf-8")
    ok &= clean(again.stdout) and clean(again.stderr)
    ok &= scan(home, "closed again", report)
    print(json.dumps(report, indent=1))
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
