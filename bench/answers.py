"""Measures "Answers in your own words" on a public question set (XQuAD, English and Vietnamese). For measuring only: the
questions and texts are not part of Effodio and are never shipped.

    python -I bench/answers.py <xquad.xx.json> <work folder> <effodio-helper.exe> [--models <folder>] [--home <folder>]
                               [--out result.json] [--rows rows.jsonl] [--prompt search] [--half first|second]

Each paragraph of the set becomes one small text file; every fourth paragraph is left out of the index, so its questions
have no answer in the files. For the others it reports whether the best sentence Effodio quotes contains the answer
(first, or among the first three), and whether the file is found at all. For the questions with no answer it reports how
many were answered with a sentence (a wrong confident answer) and how many were met with "nothing good enough".
`--rows` keeps the numbers of every question, one line each, written as it goes: a run that is stopped goes on where it
stopped when started again with the same folders. `--half` takes the first or the second half of the articles, so that a
threshold can be chosen on one half and reported on the other.
"""
import json
import os
import subprocess
import sys
import time
from pathlib import Path


def main():
    args = sys.argv[1:]
    named = {}
    for flag in ("--models", "--out", "--home", "--rows", "--prompt", "--half"):
        if flag in args:
            at = args.index(flag)
            named[flag] = args[at + 1]
            del args[at:at + 2]
    data_file, work, helper = Path(args[0]).resolve(), Path(args[1]).resolve(), str(Path(args[2]).resolve())
    data = json.loads(data_file.read_text(encoding="utf-8"))["data"]
    files = work / "files"
    files.mkdir(parents=True, exist_ok=True)
    home = Path(named["--home"]).resolve() if "--home" in named else work / "home"
    home.mkdir(parents=True, exist_ok=True)
    if "--half" in named:
        middle = len(data) // 2
        data = data[:middle] if named["--half"] == "first" else data[middle:]
    paragraphs = [p for article in data for p in article["paragraphs"]]
    kept = {}
    for number, paragraph in enumerate(paragraphs):
        if number % 4 == 3:
            continue  # its questions have no answer in the files
        name = f"p{number:04d}.txt"
        (files / name).write_text(paragraph["context"], encoding="utf-8")
        kept[number] = name
    (home / "config.json").write_text(json.dumps({
        "roots": [{"path": str(files), "exclude": []}], "device": "cpu", "ocr": False, "faces": False,
        "speech": False, "updates": False, "setup_done": True, "language": "en"}), encoding="utf-8")
    env = dict(os.environ, EFFODIO_HOME=str(home))
    if "--models" in named:
        env["EFFODIO_MODELS"] = named["--models"]
    done = subprocess.run([helper, "index", "--detached"], env=env, capture_output=True, encoding="utf-8")
    if done.returncode != 0:
        sys.exit(f"indexing failed: {done.stderr[-500:]}")
    process = subprocess.Popen([helper, "serve"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               stderr=subprocess.DEVNULL, encoding="utf-8")
    rows, counter = [], 0
    rows_file = Path(named["--rows"]) if "--rows" in named else None
    if rows_file and rows_file.exists():
        rows = [json.loads(line) for line in rows_file.read_text(encoding="utf-8").splitlines() if line.strip()]
    skip = len(rows)
    seen = 0

    def ask(request):
        nonlocal counter
        counter += 1
        process.stdin.write(json.dumps(dict(request, id=counter)) + "\n")
        process.stdin.flush()
        answer = json.loads(process.stdout.readline())
        if not answer["ok"]:
            raise RuntimeError(answer["error"])
        return answer["result"]

    try:
        assert json.loads(process.stdout.readline())["event"] == "ready"
        for number, paragraph in enumerate(paragraphs):
            for qa in paragraph["qas"]:
                seen += 1
                if seen <= skip:
                    continue
                gold = [a["text"].strip().lower() for a in qa["answers"]]
                found = ask({"op": "search", "q": qa["question"], "limit": 10})
                request = {"op": "answers", "q": qa["question"]}
                if "--prompt" in named:
                    request["prompt"] = named["--prompt"]
                said = ask(request)
                answered_in = kept.get(number)
                first = found["hits"][0] if found["hits"] else None
                rank = 0
                if answered_in:
                    for place, hit in enumerate(found["hits"], 1):
                        if hit["path"].replace("\\", "/").endswith("/" + answered_in):
                            rank = place
                            break
                right = []
                for one in said["answers"]:
                    path = one["hit"]["path"].replace("\\", "/")
                    right.append(bool(answered_in) and path.endswith("/" + answered_in) and any(g in one["text"].lower() for g in gold))
                best = said.get("best") or {}
                row = {
                    "q": qa["question"], "answerable": bool(answered_in), "rank": rank,
                    "strong": bool(first and first["strong"]), "signals": {k: first.get(k) for k in ("z", "cosine", "words")} if first else None,
                    "nothing": said["nothing"], "answers_right": right, "best": best, "ms": said["ms"],
                }
                rows.append(row)
                if rows_file:
                    with rows_file.open("a", encoding="utf-8") as out:
                        out.write(json.dumps(row, ensure_ascii=False) + "\n")
    finally:
        process.stdin.close()
        process.terminate()
        try:
            process.wait(10)
        except subprocess.TimeoutExpired:
            process.kill()

    has = [r for r in rows if r["answerable"]]
    none = [r for r in rows if not r["answerable"]]
    share = lambda part, whole: round(len(part) / len(whole), 4) if whole else None
    report = {
        "questions_with_an_answer": len(has),
        "file_recall@1": share([r for r in has if r["rank"] == 1], has),
        "file_recall@10": share([r for r in has if 1 <= r["rank"] <= 10], has),
        "sentence_right_first": share([r for r in has if r["answers_right"][:1] == [True]], has),
        "sentence_right_in_first_3": share([r for r in has if any(r["answers_right"][:3])], has),
        "no_answer_questions": len(none),
        "no_answer_called_strong_by_search": len([r for r in none if r["strong"]]),
        "no_answer_met_with_nothing_good_enough": len([r for r in none if r["nothing"]]),
        "no_answer_given_a_sentence": len([r for r in none if not r["nothing"]]),
        "answerable_met_with_nothing_good_enough": len([r for r in has if r["nothing"]]),
        "answer_ms_median": sorted(r["ms"] for r in rows)[len(rows) // 2],
    }
    text = json.dumps(report, ensure_ascii=False, indent=1)
    if "--out" in named:
        Path(named["--out"]).write_text(text, encoding="utf-8")
    sys.stdout.buffer.write((text + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
