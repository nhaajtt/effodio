"""Runs the benchmark queries through `effodio-helper serve` and reports how well and how fast it finds the answer.

    python bench/make_corpus.py <work>                       (once: builds <work>/files and <work>/queries.json)
    python bench/run.py <work> <effodio-helper.exe> [--models <folder>] [--home <folder>] [--out result.json]

The index and settings live in <work>/home, or --home (the person's own are never read). The model files are read from --models
(or $EFFODIO_MODELS). Searches run on the processor, one at a time, as the app does.

Reports recall@1 and recall@10, mean reciprocal rank (MRR) over the queries that have an answer, by language and query
style; how many questions with no answer still got a strong result; p50 and p95 of the time a search takes; and the
helper's peak memory. The size-at-scale numbers come from `cargo run --release -p effodio-core --example scale`.
"""
import ctypes
import ctypes.wintypes as wt
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path


def peak_memory(pid):
    """Peak working set in bytes of a running process (Windows)."""
    class Counters(ctypes.Structure):
        _fields_ = [("cb", wt.DWORD), ("PageFaultCount", wt.DWORD), ("PeakWorkingSetSize", ctypes.c_size_t),
                    ("WorkingSetSize", ctypes.c_size_t), ("a", ctypes.c_size_t), ("b", ctypes.c_size_t),
                    ("c", ctypes.c_size_t), ("d", ctypes.c_size_t), ("PagefileUsage", ctypes.c_size_t),
                    ("PeakPagefileUsage", ctypes.c_size_t)]
    kernel, psapi = ctypes.windll.kernel32, ctypes.windll.psapi
    kernel.OpenProcess.restype = wt.HANDLE
    handle = kernel.OpenProcess(0x1000 | 0x0010, False, pid)
    if not handle:
        return 0
    counters = Counters()
    counters.cb = ctypes.sizeof(counters)
    psapi.GetProcessMemoryInfo(wt.HANDLE(handle), ctypes.byref(counters), counters.cb)
    kernel.CloseHandle(wt.HANDLE(handle))
    return counters.PeakWorkingSetSize


def percentile(values, share):
    values = sorted(values)
    return values[min(len(values) - 1, int(round(share * (len(values) - 1))))]


def main():
    args = [a for a in sys.argv[1:]]
    named = {}
    for flag in ("--models", "--out", "--home", "--rows"):
        if flag in args:
            at = args.index(flag)
            named[flag] = args[at + 1]
            del args[at:at + 2]
    if "--answers" in args:
        args.remove("--answers")
        named["--answers"] = True
    work, helper = Path(args[0]).resolve(), str(Path(args[1]).resolve())
    home = Path(named["--home"]).resolve() if "--home" in named else work / "home"
    home.mkdir(parents=True, exist_ok=True)
    (home / "config.json").write_text(json.dumps({
        "roots": [{"path": str(work / "files"), "exclude": []}], "device": "cpu", "ocr": False, "faces": False,
        "speech": False, "updates": False, "setup_done": True, "language": "en"}), encoding="utf-8")
    env = dict(os.environ, EFFODIO_HOME=str(home))
    if "--models" in named:
        env["EFFODIO_MODELS"] = named["--models"]
    started = time.time()
    done = subprocess.run([helper, "index", "--detached"], env=env, capture_output=True, encoding="utf-8")
    index_seconds = time.time() - started
    events = [json.loads(line) for line in done.stdout.splitlines() if line.startswith("{")]
    failed = sum(e.get("failed", 0) for e in events if e.get("event") == "finished")
    if done.returncode != 0:
        sys.exit(f"indexing failed: {done.stderr[-500:]}")
    queries = json.loads((work / "queries.json").read_text(encoding="utf-8"))
    opened = time.time()
    process = subprocess.Popen([helper, "serve"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               stderr=subprocess.DEVNULL, encoding="utf-8")
    try:
        assert json.loads(process.stdout.readline())["event"] == "ready"
        start_ms = (time.time() - opened) * 1000
        rows, latencies = [], []
        for number, item in enumerate(queries):
            process.stdin.write(json.dumps({"id": number, "op": "search", "q": item["q"], "limit": 10}) + "\n")
            process.stdin.flush()
            answer = json.loads(process.stdout.readline())
            if not answer["ok"]:
                rows.append(dict(item, rank=0, error=answer["error"]))
                continue
            result = answer["result"]
            paths = [h["path"].replace("\\", "/") for h in result["hits"]]
            strong = [h for h in result["hits"] if h["strong"]]
            rank = 0
            if item["expect"]:
                for place, path in enumerate(paths, 1):
                    if any(path.endswith("/" + ok) for ok in [item["expect"]] + item.get("also", [])):
                        rank = place
                        break
            if number > 0:  # the first search loads the model
                latencies.append(result["ms"])
            first = result["hits"][0] if result["hits"] else None
            signals = {k: first.get(k) for k in ("z", "cosine", "words", "score", "strong")} if first else None
            # The sentences "Answers in your own words" would quote for the same question, and whether it said "nothing
            # good enough". Only when asked for (--answers): it reads about a hundred sentences per question.
            said = None
            if "--answers" in named:
                process.stdin.write(json.dumps({"id": 100000 + number, "op": "answers", "q": item["q"]}) + "\n")
                process.stdin.flush()
                reply = json.loads(process.stdout.readline())
                said = reply["result"] if reply["ok"] else None
            rows.append(dict(item, rank=rank, strong=len(strong), ms=result["ms"], top=paths[:1], signals=signals,
                             nothing=said["nothing"] if said else None, best=said["best"] if said else None,
                             answer_ms=said["ms"] if said else None,
                             answer_files=[a["hit"]["path"].replace("\\", "/") for a in said["answers"]] if said else None))
        memory = peak_memory(process.pid)
    finally:
        process.stdin.close()
        process.terminate()
        try:
            process.wait(10)
        except subprocess.TimeoutExpired:
            process.kill()

    def summary(group):
        answerable = [r for r in group if r["expect"]]
        if not answerable:
            return {}
        return {
            "queries": len(answerable),
            "recall@1": round(sum(r["rank"] == 1 for r in answerable) / len(answerable), 4),
            "recall@10": round(sum(1 <= r["rank"] <= 10 for r in answerable) / len(answerable), 4),
            "mrr": round(sum(1 / r["rank"] for r in answerable if r["rank"]) / len(answerable), 4),
        }

    unanswerable = [r for r in rows if not r["expect"]]
    report = {
        "files_indexed_failed": failed,
        "index_seconds": round(index_seconds, 1),
        "serve_ready_ms": round(start_ms),
        "index_bytes": sum(f.stat().st_size for f in home.glob("index.db*")),
        "all": summary(rows),
        "by_document_language": {lang: summary([r for r in rows if r["expect"] and r["expect"].startswith(lang + "/")])
                                 for lang in ("en", "vi")},
        "by_style": {s: summary([r for r in rows if r["style"] == s and r["expect"]]) for s in ("natural", "keywords", "cross")},
        "pictures": summary([r for r in rows if r["kind"] == "picture"]),
        "no_answer": {"queries": len(unanswerable), "with_a_strong_result": sum(1 for r in unanswerable if r.get("strong")),
                      "answers_said_nothing_good_enough": sum(1 for r in unanswerable if r.get("nothing"))},
        "answerable_answers_said_nothing_good_enough": sum(1 for r in rows if r["expect"] and r.get("nothing")),
        "answers_right_file_first": sum(1 for r in rows if r["expect"] and r.get("answer_files") and r["answer_files"][0].endswith("/" + r["expect"])),
        "search_ms_p50": round(statistics.median(latencies), 1),
        "search_ms_p95": round(percentile(latencies, 0.95), 1),
        "helper_peak_memory_mb": round(memory / 2**20),
        "misses": [{"q": r["q"], "expect": r["expect"], "rank": r["rank"], "top": r.get("top")} for r in rows
                   if r["expect"] and r["rank"] != 1][:40],
    }
    if "--rows" in named:
        # Per question: its answer's rank and the numbers of its first result, to calibrate "nothing good enough".
        Path(named["--rows"]).write_text(json.dumps(rows, ensure_ascii=False), encoding="utf-8")
    text = json.dumps(report, ensure_ascii=False, indent=1)
    if "--out" in named:
        Path(named["--out"]).write_text(text, encoding="utf-8")
    sys.stdout.buffer.write((text + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
