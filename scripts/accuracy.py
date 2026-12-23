#!/usr/bin/env python3
"""How often sonde is right: programs whose mistakes are known (tools/accuracy), run through the real command line.

    scripts/accuracy.py --sonde target/release/sonde [--lang python,node,go,java,projects,mended] [--only NAME …] [--write]

Each program runs on the built-in store, and what sonde says of it is held against tools/accuracy/cases.toml: the
findings (missed, or said of a program without that mistake) and the trials' verdicts. `--write` puts the figures in
docs/accuracy.md. The last line is `ok` or `failed`: failed when an answer is wrong that cases.toml does not know as
wrong, or one it knows is right now.

`projects` are jobs of open-source projects (tools/accuracy/projects.py): programs that are not ours. `mended` are jobs
of data tools with a mistake, each run as it is and with sonde's change made (tools/accuracy/mended.py): is the root
cause named, at its line, with a change that ends it?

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
LANGS = {"python": "Python", "node": "JavaScript", "go": "Go", "java": "Java", "projects": "Open-source projects", "mended": "Data tools, mended"}


def command(lang, tmp):
    """The words that run a case in `lang`, before its name: what must be built is built once."""
    if lang == "python":
        return [os.environ.get("ACCURACY_PYTHON", sys.executable), str(ROOT / "tools" / "accuracy" / "cases.py")]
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
    subprocess.run(["javac", "-d", str(classes), "-cp", jars, "src/main/java/smoke/Accuracy.java"], cwd=SMOKE / "java", check=True)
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
    shown = subprocess.run([sonde, "show", *data, str(run), "-f", "json"], cwd=home, capture_output=True, text=True, timeout=60)
    if shown.returncode:
        return {"error": f"show: {shown.stderr[-1500:]}"}
    v = json.loads(shown.stdout)
    if v["run"].get("exit") not in (0, None) or v["run"].get("incomplete"):
        return {"error": f"the program failed: {done.stdout[-1500:]}\n{done.stderr[-2500:]}"}
    return {
        "finds": sorted({m["kind"] for d in v["diagnoses"] for m in d["members"] if m["kind"] != "trial"}),
        "trials": {t["scenario"]: t["standing"] for t in v.get("trials") or []},
        "said": done.stderr,
        "requests": v["summary"]["requests"],
        "diagnoses": v["diagnoses"],
    }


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
        if not off and case.get("known"):
            print(f"{lang} {name}: right now, and cases.toml says it is known as wrong: take `known` out")
            failed = True
    done = [(n, c, g) for (n, c), g in zip(ways, ended) if "error" not in g]
    text = report(kinds, verdicts, by_lang, wrong, version(sonde), len(todo) + len(ways), done)
    if a.write and not a.only:
        page = ROOT / "docs" / "accuracy.md"
        old = page.read_text()
        page.write_text(re.sub(r"(<!-- figures -->\n).*?(<!-- /figures -->)", lambda m: m[1] + text + m[2], old, flags=re.S))
    print(text)
    print(f"accuracy: {len(todo) + len(ways)} programs, {len(wrong)} wrong answers: {'failed' if failed else 'ok'}")
    return 1 if failed else 0


def version(sonde):
    return subprocess.run([sonde, "--version"], capture_output=True, text=True).stdout.split()[-1]


def share(n, of):
    return f"{n} of {of} ({100 * n / of:.0f}%)" if of else "—"


def report(kinds, verdicts, by_lang, wrong, v, n, ways):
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
    if wrong:
        out += ["Wrong now:\n", *(f"- `{name}` ({lang}): {o}. {known or 'New.'}" for lang, name, o, known in wrong), ""]
    return "\n".join(out)


if __name__ == "__main__":
    sys.exit(main())
