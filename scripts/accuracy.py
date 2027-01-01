#!/usr/bin/env python3
"""How often sonde is right: programs whose mistakes are known (tools/accuracy), run through the real command line.

    scripts/accuracy.py --sonde target/release/sonde [--lang python,node,go,java,projects,mended,known] [--only NAME …] [--write]

Each program runs on the built-in store, and what sonde says of it is held against tools/accuracy/cases.toml: the
findings (missed, or said of a program without that mistake) and the trials' verdicts. `--write` puts the figures in
docs/accuracy.md. The last line is `ok` or `failed`: failed when an answer is wrong that cases.toml does not know as
wrong, or one it knows is right now.

`projects` are jobs of open-source projects (tools/accuracy/projects.py): programs that are not ours. `mended` are jobs
of data tools with a mistake, each run as it is and with sonde's change made (tools/accuracy/mended.py): is the root
cause named, at its line, with a change that ends it? And is the time said to be saved the time it saves, and the time
said of a store further off the time it takes there? `known` are programs that know where their own time goes
(tools/accuracy/known.py): who sent the requests, what it did with none, what each process did, where it is stuck, which
step moved.

Python needs boto3; node, go and java the packages of tools/sdk-smoke (`npm ci`, and what go and mvn fetch); projects and
mended tools/accuracy/requirements.txt, in the Python ACCURACY_PROJECTS_PYTHON names (s3fs holds botocore back).
"""

import argparse
import collections
import concurrent.futures
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
SMOKE = ROOT / "tools" / "sdk-smoke"
OURS = tomllib.loads((ROOT / "tools" / "accuracy" / "cases.toml").read_text())
THEIRS = tomllib.loads((ROOT / "tools" / "accuracy" / "projects.toml").read_text())
MENDED = tomllib.loads((ROOT / "tools" / "accuracy" / "mended.toml").read_text())
# held to the programs that are about it alone (cases.toml's head says why)
OWN = {"obs.serial": {"uploads-one-after-another", "uploads-eight-at-once", "each-object-names-the-next", "a-large-object-streamed-in-chunks"}}
LANGS = {"python": "Python", "node": "JavaScript", "go": "Go", "java": "Java", "projects": "Open-source projects", "mended": "Data tools, mended", "known": "Where the time went"}


def command(lang, tmp):
    """The words that run a case in `lang`, before its name: what must be built is built once."""
    if lang in ("python", "known"):
        return [os.environ.get("ACCURACY_PYTHON", sys.executable), str(ROOT / "tools" / "accuracy" / ("known.py" if lang == "known" else "cases.py"))]
    if lang in ("projects", "mended"):
        return [os.environ.get("ACCURACY_PROJECTS_PYTHON", sys.executable), str(ROOT / "tools" / "accuracy" / f"{lang}.py")]
    if lang == "node":
        return ["node", str(SMOKE / "node" / "accuracy.mjs")]
    if lang == "go":
        subprocess.run(["go", "build", "-o", str(tmp / "accuracy-go"), "./accuracy"], cwd=SMOKE / "go", check=True)
        return [str(tmp / "accuracy-go")]
    classes, path = tmp / "classes", tmp / "classpath"
    subprocess.run(["mvn", "-q", "-B", "org.apache.maven.plugins:maven-dependency-plugin:build-classpath", f"-Dmdep.outputFile={path}"], cwd=SMOKE / "java", check=True)
    jars = path.read_text().strip()
    subprocess.run(["javac", "-d", str(classes), "-cp", jars, "src/main/java/smoke/Accuracy.java", "src/main/java/smoke/Known.java"], cwd=SMOKE / "java", check=True)
    return ["java", "-XX:TieredStopAtLevel=1", "-cp", f"{classes}{os.pathsep}{jars}", "smoke.Accuracy"]


def ask(sonde, tmp, lang, words, name, case):
    """What sonde says of one program: the kinds it found, and each trial's standing."""
    home = tmp / f"{lang}-{name}"
    home.mkdir()
    if "config" in case:
        (home / "sonde.toml").write_text(case["config"])
    if lang == "mended":
        # (in the folder it runs in, as a user's script is: its lines are read there)
        script = home / pathlib.Path(words[1]).name
        script.write_text(pathlib.Path(words[1]).read_text())
        words = [words[0], script.name]
    run, data = home / "run.sonde", ["--data-dir", str(home / "data")]
    trial = [f"--trial={','.join(case['trial'])}"] if "trial" in case else []
    prefix = "accuracy-{trial}/" if trial else "accuracy/"
    done = subprocess.run([sonde, "run", *data, "-e", "demo", *trial, *case.get("args", []), "-o", str(run), "--", *words, name, prefix], cwd=home, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=300)
    if done.returncode not in (0, 1) or not run.exists():
        return {"error": f"exit {done.returncode}\n{done.stdout[-1500:]}\n{done.stderr[-2500:]}"}
    shown = subprocess.run([sonde, "show", *data, str(run), "-f", "json", "--all"], cwd=home, capture_output=True, text=True, timeout=60)
    if shown.returncode:
        return {"error": f"show: {shown.stderr[-1500:]}"}
    v = json.loads(shown.stdout)
    if v["run"].get("exit") not in (0, None) or v["run"].get("incomplete"):
        return {"error": f"the program failed: {done.stdout[-1500:]}\n{done.stderr[-2500:]}"}
    return {
        "finds": sorted({m["kind"] for d in v["diagnoses"] for m in d["members"] if m["kind"] != "trial"}),
        "trials": {t["scenario"]: t["standing"] for t in v.get("trials") or []},
        "rests": sorted({x["kind"] for x in ((v.get("why") or {}).get("premises") or {}).get("premises", [])}),
        "said": done.stderr,
        "requests": v["summary"]["requests"],
        "diagnoses": v["diagnoses"],
        "disagree": disagree(v),
    }


def disagree(v):
    """The figures of one run that say one thing in two ways (`show -f json --all`), where they do not say the same."""
    waiting, time, parts = v["waiting"], v.get("time"), (v.get("limit") or {}).get("parts")
    store = waiting["waitingMs"]
    said = {"the kinds": sum(k["waitedMs"] for k in waiting["byKind"])}
    lines = (v.get("ledger") or {}).get("callers", [])
    # (a request that names no line is in none of them)
    if sum(c["requests"] for c in lines) == v["summary"]["requests"]:
        said["the program's lines"] = sum(c["waitedMs"] for c in lines)
    # (between an attempt that failed and the next nothing is asked: said apart, and in what limits a run with its cause)
    between = (time or {}).get("backoffMs") or 0
    if time:
        said["the headline"] = time["waitingMs"]
        said["the run less its own"] = time["wallMs"] - time["ownMs"] - between
    if parts:
        said["what limits it"] = sum(parts[p] for p in ("firstByteMs", "transferMs", "throttledMs", "failedMs")) - between
    # (each is rounded to a tenth where it is written)
    room = 0.5 + 0.1 * len(waiting["byKind"]) + 0.002 * store
    return [f"waited for the store {store:.1f} ms, and {ms:.1f} by {what}" for what, ms in said.items() if abs(ms - store) > room]


def mended(sonde, tmp, words, name, case):
    """One job of mended.py, asked as it is and with the change made: what was right of the way from one to the other."""
    before, after = (ask(sonde, tmp, "mended", words, n, {}) for n in (name, f"{name}-mended"))
    if "error" in before or "error" in after:
        return {"error": before.get("error") or after.get("error")}
    # (the root cause heads the first diagnosis, or the second: what saves most time is first, and times are close here)
    found = next((m for d in before["diagnoses"][:2] for m in d["members"][:1] if m["kind"] == case["root"]), None)
    code = [a.get("code") or "" for a in (found or {}).get("at") or []]
    return {
        "said": before["said"] + after["said"],
        "requests": (before["requests"], after["requests"]),
        "steps": {
            "root cause": found is not None,
            "line": any(case["line"] in c for c in code[:1]),
            "change": case["change"] in ((found or {}).get("fix") or {}).get("code", ""),
            "fewer requests": after["requests"] <= before["requests"] * case["left"],
            "gone": case["root"] not in after["finds"],
        },
    }


def job(sonde, home, words, name, args=(), env=None):
    """One run of a program, and what `show` says of it; its own words, and sonde's."""
    home.mkdir(exist_ok=True)
    script = pathlib.Path(words[1])
    if script.suffix == ".py":
        # (in the folder it runs in, as a user's script is)
        (home / script.name).write_text(script.read_text())
        script = script.name
    for left in home.glob("*.db"):
        left.unlink()
    n = len(list(home.glob("run-*.sonde")))
    run, data = home / f"run-{n}.sonde", ["--data-dir", str(home / "data")]
    done = subprocess.run([sonde, "run", *data, "-e", "demo", *args, "-o", str(run), "--", words[0], str(script), *words[2:], name, "time/"], cwd=home, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=300, env={**os.environ, **(env or {})})
    if done.returncode not in (0, 1) or not run.exists():
        raise RuntimeError(f"exit {done.returncode}\n{done.stdout[-1500:]}\n{done.stderr[-2500:]}")
    shown = subprocess.run([sonde, "show", *data, str(run), "-f", "json", "--all"], cwd=home, capture_output=True, text=True, timeout=60)
    if shown.returncode:
        raise RuntimeError(f"show: {shown.stderr[-1500:]}")
    return json.loads(shown.stdout), done


def worked_ms(v):
    """The program's time, but for what it took to exit once its work was done (delta-rs under Python 3.13 hangs there)."""
    ending = sum(p["ms"] for p in v["why"]["whole"]["parts"] if p["state"] == "ending")
    return v["run"]["programMs"] - ending


def there(sonde, tmp, words, name):
    """The time a job of mended.py takes on a store that answers after 25 ms."""
    return worked_ms(job(sonde, tmp / f"far-{name}", words, name, ["--latency", "25"])[0])


def saved(sonde, tmp, words, name, there):
    """Of a job of mended.py: the time sonde says its changes save, held to the time the mended job does save (each run
    three times, the middle one kept); and the time it says of a store 25 ms off, to the time it takes on one."""
    home = tmp / f"time-{name}"
    runs = [[job(sonde, home, words, n)[0] for n in (name, f"{name}-mended")] for _ in range(3)]
    before = sorted((r[0] for r in runs), key=worked_ms)[1]
    after = sorted((r[1] for r in runs), key=worked_ms)[1]
    was, now = worked_ms(before), worked_ms(after)
    said = sum(d["savesMs"] for d in before["diagnoses"])
    ranges = [d.get("simulated") or {"low": d["savesMs"], "high": d["savesMs"]} for d in before["diagnoses"]]
    low, high = (sum(r[k] for r in ranges) for k in ("low", "high"))
    far = before["why"].get("atStore") or {}
    most = far.get("wallMs", 0)
    least = far.get("leastMs", most)
    return {
        "was": was,
        "now": now,
        "said": said,
        "range": (low, high),
        "far": (least, most, there),
        "steps": {
            # within twice, or a tenth of the run: a run of half a second is not timed closer than that
            "time saved": (was - now) / 2 <= said <= (was - now) * 2 or abs(said - (was - now)) <= was / 10,
            # and what it did save is in the range beside the figure, to a twentieth of the run (three runs' own spread)
            "range": low - was / 20 <= was - now <= high + was / 20,
            "time at 25 ms": least * 0.75 <= there <= most * 1.25,
        },
    }


def near(said, true):
    return abs(said - true) <= max(80, true * 0.15)


def who_sent_it(ask):
    v, true, _ = ask()
    nodes = v["why"]["paths"]["nodes"]
    way = lambda n: [n["place"].split()[-1], *(way(nodes[n["parent"]]) if n["parent"] >= 0 else [])]  # noqa: E731
    led = collections.Counter()
    for n in nodes:
        # (where it only computed, after an await say, has no request to be led to)
        if way(n)[0] == "fetch" and n["requests"]:
            led[(way(n) + ["nothing"])[1]] += n["requests"]
    return led == true, f"{dict(led)}, and is {true}"


def with_no_request(ask):
    v, true, _ = ask()
    parts = {p["state"]: p for p in v["why"]["whole"]["parts"]}
    lines = {s: f for s, f in {"sleeping": "nap", "computing": "crunch", "children": "child", "threads": "join"}.items() if s in true}
    # (the function's own lines: what the SDK computed is in the same state)
    said = {s: sum(x["ms"] for x in parts.get(s, {}).get("lines", []) if x["place"].endswith(f" {f}")) for s, f in lines.items()}
    whole = sum(p["ms"] for p in parts.values())
    ok = all(near(said[s], true[s]) for s in lines) and abs(whole - v["run"]["programMs"]) < 2
    return ok, f"{ {s: round(x) for s, x in said.items()} }, and is { {s: round(x) for s, x in true.items()} }; {whole:.0f} of {v['run']['programMs']:.0f} ms said"


def each_process(ask):
    v, true, _ = ask()
    sent = sorted((p["requests"] for p in v["why"]["whole"]["processes"]), reverse=True)
    want = [true["requests"]] * true["processes"]
    return sent[: true["processes"]] == want and not sum(sent[true["processes"] :]), f"{sent} requests by process, and is {want}"


def where_it_is_stuck(ask):
    _, _, done = ask()
    line = next((x for x in done.stderr.splitlines() if "nothing has happened" in x), "")
    return "a thread or an event" in line and " held" in line, line or "nothing said"


def which_step_moved(ask):
    _, was, _ = ask({"KNOWN_NAP": "0.9"})
    v, now, _ = ask({"KNOWN_NAP": "0.3"})
    steps = v["since"]["change"]["steps"]
    first, moved = steps[0], now["sleeping"] - was["sleeping"]
    ok = (first["kind"], first["moved"]) == ("sleeping", "faster") and near(-first["ms"], -moved)
    return ok, f"{first['kind']} {first['moved']} by {first['ms']:.0f} ms, and is sleeping, by {moved:.0f}"


MORE_IN_VAIN = "more at once will not help: "


def parts_of(v):
    p = v["limit"]["parts"]
    return p["programInMs"], p["firstByteMs"] + p["transferMs"]


def one_waited_for(ask):
    """Of one long request: how much of it was the program's own work, and the store's."""
    v, true, _ = ask()
    program, _ = parts_of(v)
    # (what the buffers between them held, the program worked on once its request was over: its own time as well)
    own = v["limit"]["parts"]["programMs"]
    # what limits the run is whichever really took more of it: a slow store that took 64 MiB to begin with is the limit,
    # and to call that the program would be as wrong (either word is right within a tenth)
    store = true["store"] + true.get("seed", 0)
    mine = v["limit"]["wallMs"] - store
    limit = v["limit"]["kind"]
    limits = (limit == "program" or mine <= 1.1 * store) and (limit in ("firstByte", "transfer") or store <= 1.1 * mine)
    ok = program >= 0.4 * true["working"] and own >= 0.85 * true["working"] and limits
    return ok, f"{limit}, {program:.0f} ms of its own inside requests, {own:.0f} in all, and worked {true['working']:.0f} in them; the store took {store:.0f} of {v['limit']['wallMs']:.0f}"


def many_waited_for(ask):
    v, true, _ = ask(args=("--latency", "20"))
    program, store = parts_of(v)
    said, is_ = program / (program + store), true["program"] / (true["program"] + true["store"])
    return abs(said - is_) <= 0.08, f"requests waited for the program {said:.0%} of the time, and did {is_:.0%}"


def not_the_store(ask):
    v, _, _ = ask(args=("--latency", "20"))
    ok = MORE_IN_VAIN in v["limit"]["text"] and not v["limit"].get("fixes")
    return ok, v["limit"]["text"]


def the_store_it_is(ask):
    v, _, _ = ask(args=("--latency", "40"))
    program, store = parts_of(v)
    ok = v["limit"]["kind"] in ("firstByte", "concurrency") and MORE_IN_VAIN not in v["limit"]["text"] and program < 0.15 * store
    return ok, f"{v['limit']['kind']}, {program:.0f} ms of {program + store:.0f} waiting for the program"


KNOWN = {
    "who-sent-it": ("Which function led to the requests of one it shares", who_sent_it),
    "with-no-request": ("What it did with no request in flight, and at which line", with_no_request),
    "each-process": ("What each process sent", each_process),
    "where-it-is-stuck": ("Where it is while nothing happens", where_it_is_stuck),
    "which-step-moved": ("Which step of two runs got faster, and by how much", which_step_moved),
    "a-body-made-as-it-goes": ("Whom a long upload waited for: the program that made its body", one_waited_for),
    "an-answer-taken-slowly": ("Whom a long download waited for: the program that worked on it", one_waited_for),
    "bodies-late": ("Of requests at once, the part they waited for the program", many_waited_for),
    "threads-share-an-interpreter": ("32 threads of one interpreter: is the store the limit?", not_the_store),
    "the-store-is-far": ("The same of a store that is far: it is", the_store_it_is),
    "node-who-sent-it": ("Node.js: which function led to the requests of one it shares", who_sent_it),
    "node-with-no-request": ("Node.js: what it computed and waited for with no request in flight, and at which line", with_no_request),
    "java-who-sent-it": ("Java: which function led to the requests of one it shares", who_sent_it),
    "java-with-no-request": ("Java: what it did with no request in flight, and at which line", with_no_request),
}


def lang_of(question):
    """The language whose tools a question of KNOWN needs."""
    return "java" if question.startswith("java-") else "known"


def answer(sonde, tmp, words, name):
    if name.startswith("node-"):
        words = ["node", str(SMOKE / "node" / "known.mjs")]
    elif name.startswith("java-"):
        words = [*words[:-1], "smoke.Known"]

    def ask(env=None, args=()):
        v, done = job(sonde, tmp / f"known-{name}", words, re.sub("^(node|java)-", "", name), args, env=env)
        return v, json.loads(done.stdout.strip().splitlines()[-1]), done

    right, said = KNOWN[name][1](ask)
    return {"right": right, "said": said}


def tried(f, *args):
    try:
        return f(*args)
    except (RuntimeError, KeyError, IndexError, ValueError, subprocess.TimeoutExpired) as e:
        return {"error": f"{type(e).__name__}: {e}"}


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--sonde", required=True)
    p.add_argument("--lang", default=",".join(LANGS))
    p.add_argument("--only", nargs="*")
    p.add_argument("--jobs", type=int, default=max(2, (os.cpu_count() or 2) - 1))
    p.add_argument("--write", action="store_true")
    p.add_argument("-v", action="store_true", help="print what the runs said")
    a = p.parse_args()
    sonde, langs = str(pathlib.Path(a.sonde).resolve()), a.lang.split(",")
    todo = [(lang, name, c) for ours, cases in ((True, OURS), (False, THEIRS)) for name, c in cases.items() for lang in (["python", *c.get("also", [])] if ours else ["projects"]) if lang in langs and (not a.only or name in a.only)]
    ways = [(n, c) for n, c in MENDED.items() if "mended" in langs and (not a.only or n in a.only)]
    asked = [n for n in KNOWN if lang_of(n) in langs and (not a.only or n in a.only)]
    kinds = collections.defaultdict(collections.Counter)
    verdicts = collections.defaultdict(collections.Counter)
    by_lang = collections.defaultdict(collections.Counter)
    wrong, failed = [], False
    with tempfile.TemporaryDirectory(prefix="sonde-accuracy-") as t:
        tmp = pathlib.Path(t)
        words = {lang: command(lang, tmp) for lang in langs}
        one = lambda x: ask(sonde, tmp, x[0], words[x[0]], x[1], x[2])  # noqa: E731
        # (those held to a finding of the time have the machine to themselves: a pause of 10 ms ends a loop)
        timed = [x for x in todo if any(x[1] in names for names in OWN.values())]
        first = {id(x): one(x) for x in timed}
        with concurrent.futures.ThreadPoolExecutor(a.jobs) as pool:
            rest = [x for x in todo if id(x) not in first]
            first |= dict(zip(map(id, rest), pool.map(one, rest)))
            ended = list(pool.map(lambda x: mended(sonde, tmp, words["mended"], *x), ways))
        answers = [first[id(x)] for x in todo]
        # (the time is what these are asked: each has the machine to itself,
        # or waits for its store, 25 ms a request)
        with concurrent.futures.ThreadPoolExecutor(3) as pool:
            far = list(pool.map(lambda w: tried(there, sonde, tmp, words["mended"], w[0]), ways))
        times = [t if isinstance(t, dict) else tried(saved, sonde, tmp, words["mended"], n, t) for (n, _), t in zip(ways, far)]
        answered = [tried(answer, sonde, tmp, words[lang_of(n)], n) for n in asked]
    for name, got in zip(asked, answered):
        if not got.get("right"):
            o = got.get("error") or got["said"]
            wrong.append((LANGS["known"], name, o, None))
            print(f"known {name}: {o}")
            failed = True
        elif a.v:
            print(f"known {name}: {got['said']}")
    for (name, case), got in zip(ways, times):
        if "error" in got:
            print(f"mended {name}: could not be timed: {got['error']}")
            failed = True
            continue
        for step, right in got["steps"].items():
            if not right:
                o = f"{step}: said {got['said']:.0f} ms ({got['range'][0]:.0f} to {got['range'][1]:.0f}), saved {got['was'] - got['now']:.0f}; at 25 ms said {got['far'][0]:.0f} to {got['far'][1]:.0f}, took {got['far'][2]:.0f}"
                wrong.append((LANGS["mended"], name, o, case.get("known")))
                print(f"mended {name}: {o}")
                failed |= not case.get("known")
    for (name, case), got in zip(ways, ended):
        if "error" in got:
            print(f"mended {name}: could not be asked: {got['error']}")
            failed = True
            continue
        if a.v:
            print(f"---- mended {name}\n{got['said']}")
        for step, right in got["steps"].items():
            if not right:
                o = f"{step}: not so ({got['requests'][0]} requests, then {got['requests'][1]})"
                wrong.append((LANGS["mended"], name, o, case.get("known")))
                print(f"mended {name}: {o}")
                failed |= not case.get("known")
    for (lang, name, case), got in zip(todo, answers):
        if "error" in got:
            print(f"{lang} {name}: could not be asked: {got['error']}")
            failed = True
            continue
        if a.v:
            print(f"---- {lang} {name}\n{got['said']}")
        # (a figure that says two things is wrong once, whatever the program)
        for o in got["disagree"]:
            wrong.append((LANGS[lang], name, o, None))
            print(f"{lang} {name}: {o}")
            failed = True
        off = []
        if "finds" in case:
            true = {k for k in case["finds"] if not k.startswith("~")}
            either = {k[1:] for k in case["finds"] if k.startswith("~")}
            said = {k for k in got["finds"] if name in OWN.get(k, {name})} - either
            for k in true | said:
                one = "right" if k in true & said else "missed" if k in true else "wrong"
                kinds[k][one] += 1
                by_lang[lang][one] += 1
                if one != "right":
                    off.append(f"{k} {'missed' if one == 'missed' else 'said, and is not so'}")
            by_lang[lang]["programs"] += 1
            by_lang[lang]["quiet"] += not true
            by_lang[lang]["quiet, and left alone"] += not true and not said
        if "rests" in case and sorted(case["rests"]) != got["rests"]:
            off.append(f"rests on {', '.join(got['rests']) or 'nothing'}, and does on {', '.join(case['rests']) or 'nothing'}")
        for scenario, want in case.get("trial", {}).items():
            have = got["trials"].get(scenario, "nothing")
            # an alarm where all was well, or none where it was not; or the wrong one of degraded and broke
            one = "right" if have == want else "wrong" if want == "survived" else "missed" if have in ("survived", "untested", "nothing") else "other"
            verdicts[scenario][one] += 1
            verdicts[scenario]["unclear"] += have == "unclear"
            if one != "right":
                off.append(f"under {scenario}: {have}, and is {want}")
        for o in off:
            known = case.get("known")
            wrong.append((LANGS[lang], name, o, known))
            print(f"{lang} {name}: {o}{f' (known: {known})' if known else ''}")
            failed |= not known
        if off and not case.get("known") and not a.v:
            # (what sonde said, whole: a wrong answer that comes once in many runs is read here or nowhere)
            print(got["said"])
        if not off and case.get("known"):
            print(f"{lang} {name}: right now, and cases.toml says it is known as wrong: take `known` out")
            failed = True
    done = [(n, c, g) for (n, c), g in zip(ways, ended) if "error" not in g]
    text = report(kinds, verdicts, by_lang, wrong, version(sonde), len(todo) + len(ways) + len(asked), done, [(n, g) for (n, _), g in zip(ways, times) if "error" not in g], list(zip(asked, answered)))
    if a.write and not a.only:
        page = ROOT / "docs" / "accuracy.md"
        old = page.read_text()
        page.write_text(re.sub(r"(<!-- figures -->\n).*?(<!-- /figures -->)", lambda m: m[1] + text + m[2], old, flags=re.S))
    print(text)
    print(f"accuracy: {len(todo) + len(ways) + len(asked)} programs, {len(wrong)} wrong answers: {'failed' if failed else 'ok'}")
    return 1 if failed else 0


def version(sonde):
    return subprocess.run([sonde, "--version"], capture_output=True, text=True).stdout.split()[-1]


def share(n, of):
    return f"{n} of {of} ({100 * n / of:.0f}%)" if of else "—"


def report(kinds, verdicts, by_lang, wrong, v, n, ways, times, answered):
    all_kinds = sum(kinds.values(), collections.Counter())
    langs = sum(by_lang.values(), collections.Counter())
    tried = sum(verdicts.values(), collections.Counter())
    out = [
        f"sonde {v}, {n} programs.\n",
        "| | |",
        "|---|---|",
        f"| Mistakes found | {share(all_kinds['right'], all_kinds['right'] + all_kinds['missed'])} |",
        f"| Findings said that are so | {share(all_kinds['right'], all_kinds['right'] + all_kinds['wrong'])} |",
        f"| Right programs left alone | {share(langs['quiet, and left alone'], langs['quiet'])} |",
        f"| Trials' verdicts right | {share(tried['right'], sum(tried.values()) - tried['unclear'])} |",
        f"| … and of all, `unclear`: it says it cannot tell | {share(tried['unclear'], sum(tried.values()) - tried['unclear'])} |",
        "",
        "| Finding | Found | Missed | Said, and not so |",
        "|---|---|---|---|",
        *(f"| `{k}` | {c['right']} | {c['missed']} | {c['wrong']} |" for k, c in sorted(kinds.items())),
        "",
        "| Trial | Right | Harm missed | Alarm, and all was well | Degraded and broke mixed up |",
        "|---|---|---|---|---|",
        *(f"| `{k}` | {c['right']} | {c['missed']} | {c['wrong']} | {c['other']} |" for k, c in sorted(verdicts.items())),
        "",
        "| Program in | Programs with findings to hold | Found | Missed | Said, and not so |",
        "|---|---|---|---|---|",
        *(f"| {LANGS[k]} | {c['programs']} | {c['right']} | {c['missed']} | {c['wrong']} |" for k, c in by_lang.items()),
        "",
    ]
    if ways:
        yes = lambda g, s: "yes" if g["steps"][s] else "**no**"  # noqa: E731
        out[8:8] = [f"| Mended by what sonde says, start to end | {share(sum(all(g['steps'].values()) for *_, g in ways), len(ways))} |"]
        out += [
            "| Data tool's job | Root cause | Its line | The change | Requests | Then gone |",
            "|---|---|---|---|---|---|",
            *(f"| `{n}` | `{c['root']}`: {yes(g, 'root cause')} | {yes(g, 'line')} | {yes(g, 'change')} | {g['requests'][0]:,} → {g['requests'][1]:,} | {yes(g, 'gone')} |" for n, c, g in ways),
            "",
        ]
    if times:
        s = lambda ms: f"{ms / 1000:.2f} s"  # noqa: E731
        out += [
            "| Data tool's job | Took | Mended | Saved | Said to save | Between | At 25 ms, said | Took there |",
            "|---|---|---|---|---|---|---|---|",
            *(f"| `{n}` | {s(g['was'])} | {s(g['now'])} | {s(g['was'] - g['now'])} | {s(g['said'])} | {s(g['range'][0])} to {s(g['range'][1])} | {'' if g['far'][0] == g['far'][1] else s(g['far'][0]) + ' to '}{s(g['far'][1])} | {s(g['far'][2])} |" for n, g in times),
            "",
        ]
    if answered:
        out += ["| Asked of a program that knows | |", "|---|---|", *(f"| {KNOWN[n][0]} | {'right' if g.get('right') else '**wrong**'} |" for n, g in answered), ""]
    if wrong:
        out += ["Wrong now:\n", *(f"- `{name}` ({lang}): {o}. {known or 'New.'}" for lang, name, o, known in wrong), ""]
    return "\n".join(out)


if __name__ == "__main__":
    sys.exit(main())
