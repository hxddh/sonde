#!/usr/bin/env python3
"""Every word sonde says, in every language, and no word it does not say:
the keys of app/locales/en.json must all be in the other locales, with the
same %{placeholders}, and each must be used — named whole in the app's or the
viewer's source, a phrase Rust says (`phrase.<key>`, `core.<key>`: the key
named in crates/, a fact's label, a probe's id), or a member of a family a
template builds its keys from
(t(`trial.${standing}`)). A family is listed here with its members, key by
key: a prefix alone passes nothing (15.0 had 87 keys that passed only by
one), a member with no words fails, and so does a template whose family is
not listed. A key nothing uses is a sentence nobody keeps true (14.0 had 48).

And what the app stopped saying is said: every key en.json had at the last
release tag (vX.Y.Z) and has no more is named — its key, its English words,
or a family it was of (`core.wp.*`, for a part of sonde removed whole) — in
CHANGELOG.md's newest Removed or Changed section, or listed in
`GONE` below with the reason it is no loss (reworded under another key). 23.0
dropped the sidebar's request count and nobody's list said so."""
import json, pathlib, re, subprocess, sys

top = pathlib.Path(__file__).resolve().parent.parent
root = top / "app" / "locales"
bad = 0


def words(f):
    """A locale's file: a key written twice would silently be the last one's words (46.0)."""
    pairs = json.loads(f.read_text(), object_pairs_hook=lambda p: p)
    said = {}
    for k, v in pairs:
        if k in said:
            print(f"{f.name}: {k} is there twice")
            globals()["bad"] += 1
        said[k] = v
    return said


en = words(root / "en.json")
holes = lambda s: sorted(set(re.findall(r"%\{(\w+)\}", s)))
for f in sorted(root.glob("*.json")):
    if f.name == "en.json":
        continue
    other = words(f)
    for k, v in en.items():
        if k not in other:
            print(f"{f.name}: missing {k}")
            bad += 1
        # a phrase's other language may leave out what English needs (its plural %{s}, an "it")
        elif k.startswith(("phrase.", "core.")):
            if not set(holes(other[k])) <= set(holes(v)):
                print(f"{f.name}: {k} has {holes(other[k])}, English has only {holes(v)}")
                bad += 1
        # a count of one may write its "1" out (English) or keep %{n} (Chinese)
        elif [h for h in holes(v) if not (k.endswith(".one") and h == "n")] != [h for h in holes(other[k]) if not (k.endswith(".one") and h == "n")]:
            print(f"{f.name}: {k} has {holes(other[k])}, English has {holes(v)}")
            bad += 1
    for k in other.keys() - en.keys():
        print(f"{f.name}: {k} is not in en.json")
        bad += 1

# The families of keys a template builds, each with its members: what the
# value in the template can be. A new member is added here with its words.
FAMILIES = {
    "audit.action.": "abortUploads deleteVersions restoreObject deleteObjects putLifecycle runProbes",
    "board.": "whole data traffic latency errors where",
    "data.": "used idle over failed",
    "data.as.": "first again copied left new same replaced failed",
    "publish.": "write mark delete risk wait commit free",
    "publish.risk.": "gone early",
    "aftermath.": "wentOn stopped unknown again told",
    "aftermath.about.": "wentOn stopped unknown again told",
    "over.": "unread read same of by",
    "lineage.": "stands used lost",
    "evidence.": "read wrote deleted failed listed looked",
    "review.": "proven evidence unproven",
    "review.now.": "gone still unknown",
    "review.failed.": "start ended late unread",
    "came.": "missed unlooked asked left",
    "took.": "used left again",
    "windows.": "broken open held",
    "origins.": "given named listed page written",
    "order.for.": "write read page list answer source upload",
    "byGroup.": "prefix size caller key",
    "costBy.": "write list read free",
    "endpoints.failed.": "credentials unreachable keysRefused other",
    "endpoints.next.": "credentials unreachable keysRefused other",
    "failures.": "throttled server client transport injected",
    "flows.": "ok notfound clienterror servererror",
    "head.": "program firstByte store roundTrips concurrency transfer throttled failed",
    "jobs.state.": "running finished failed cancelled",
    "store.listFailed.": "denied other",
    "store.listNext.": "credentials unreachable keysRefused denied other",
    "mpu.lifecycle.": "covered partial missing unknown",
    "palette.": "light dark system",
    "prefixUse.limit.": "reads writes",
    "saves.basis.": "ms cost requests",
    "scenario.": "slowdown error lost-answer fail-complete cut-body lost-race skew complete-500 slow-first-byte stale-list late-object other-writer new-file slow s3-limits denied crash two-copies",
    "scenario.about.": "slowdown error lost-answer fail-complete cut-body lost-race skew complete-500 slow-first-byte stale-list late-object other-writer new-file slow s3-limits denied crash two-copies",
    "settings.path.": "config exports downloads audit",
    "state.": "starting loading client computing store threads sleeping children network waiting ending unknown",
    "family.": "around computing store waiting",
    "paths.by.": "time requests bytes cost",
    "spent.": "program firstByte transfer throttled failed unsplit",
    "split.by.": "kind prefix size caller key",
    "trial.": "survived told leftovers degraded broke untested refused unclear",
    "verdict.": "pass fail differs unsupported error skipped requests waiting cost transfer errors warnings p95",
    "why.": "obs.unfinished obs.orphans obs.small obs.small.parts obs.commits obs.relog obs.hot obs.hot.many obs.hot.head obs.hot.mixed obs.rangeagain obs.nearranges obs.wholeread obs.smallreads obs.listed obs.crawl obs.headget obs.headget.one obs.deletes obs.rmw obs.rmw.log obs.rmw.one obs.polled obs.pages obs.copied obs.rewritten obs.unread obs.headlisted obs.growing obs.deletedfirst obs.earlymarker obs.mixedread obs.siblings obs.siblings.read obs.firstpage obs.firstpage.asked obs.clockkeys obs.nameorder obs.raced obs.passedover obs.movedfirst obs.nameinuse obs.staleround obs.ownoutput obs.misspelt obs.deletedinuse obs.tagslost obs.renewed obs.notstored obs.failed obs.failed.read obs.failed.store obs.slower obs.partlost obs.emptied obs.sweptunread obs.offsetlost obs.abortedinuse obs.classlost obs.metaignored obs.storedasked obs.mirrored obs.stoppedatgap obs.elsewhere obs.neverread obs.unusednames obs.readagain obs.overlap obs.laterlook obs.deletednewer obs.untyped obs.cachedlong obs.tagged obs.latekeys obs.leftover obs.metalost obs.coldsmall obs.coldsmall.gone obs.piecemeal obs.throttled obs.throttled.rate obs.serial obs.prefixrate obs.connections obs.connections.cli obs.connections.line obs.checksum obs.pool obs.pool.untold",
}

# used: the key's own text in the source, or a member of a listed family
sources = [p for d in ("app/src", "viewer") for p in (top / d).rglob("*.ts*") if ".nsh" not in p.parts] + [top / "app" / "App.tsx"]
text = "\n".join(p.read_text() for p in sources if p.exists())
templates = set(re.findall(r"`([a-zA-Z][\w-]*(?:\.[\w-]+)*\.)\$\{", text))
members = set()
for prefix, names in FAMILIES.items():
    if prefix not in templates:
        print(f"check-locales: the family {prefix}* is listed and no template builds it: delete it")
        bad += 1
    for name in names.split():
        members.add(prefix + name)
        if prefix + name not in en:
            print(f"en.json: {prefix}{name} is a member of {prefix}* and has no words")
            bad += 1
for prefix in sorted(templates - FAMILIES.keys()):
    if any(k.startswith(prefix) for k in en):
        print(f"check-locales: a template builds {prefix}* keys and the family is not listed: name its members in FAMILIES")
        bad += 1
# what Rust says: the phrase's key named in its source (a fact by its label, a probe's catalog by its id)
rust = "\n".join(p.read_text() for p in (top / "crates").rglob("*.rs"))


def said_by_rust(k):
    key = k.split(".", 1)[1]
    if key.startswith("fact."):
        return f'"{key[5:]}"' in rust
    probe = re.fullmatch(r"probe\.(.+)\.(title|description|aws)", key)
    if probe:
        return f'"{probe.group(1)}"' in rust or probe.group(1).startswith("checksum.")
    return f'"{key}"' in rust


families = 0
said = 0
for k in en:
    if k.startswith(("phrase.", "core.")):
        if said_by_rust(k):
            said += 1
        else:
            print(f"en.json: {k} is a phrase Rust does not say")
            bad += 1
        continue
    base = k[: -len(".one")] if k.endswith(".one") else k
    if f'"{base}"' in text or f"'{base}'" in text or f"`{base}`" in text:
        continue
    if base in members:
        families += 1
        continue
    print(f"en.json: {k} is used nowhere")
    bad += 1

# Keys gone since the last release, each named in the changelog or here with why it is no loss. Emptied at each
# release (a release's changelog says what went); a key here is one whose words still reach the reader.
GONE: dict[str, str] = {
    "shape.peakRate": "signal.perSecond has the same words; fewer than one a second is said a minute or an hour (56.0)",
}


def git(*args):
    return subprocess.run(["git", "-C", str(top), *args], capture_output=True, text=True)


def last_release():
    """The newest vX.Y.Z tag here, else fetched (a shallow CI checkout has none): its en.json, or None."""
    semver = lambda tags: sorted((t for t in tags if re.fullmatch(r"v\d+\.\d+\.\d+", t)), key=lambda t: [int(x) for x in t[1:].split(".")])
    tags = semver(git("tag", "--list", "v*").stdout.split())
    if not tags:
        remote = semver(re.findall(r"refs/tags/(v[\d.]+)$", git("ls-remote", "--tags", "origin").stdout, re.M))
        if remote and git("fetch", "--quiet", "--depth=1", "origin", "tag", remote[-1], "--no-tags").returncode == 0:
            tags = remote
    if not tags:
        return None, None
    shown = git("show", f"{tags[-1]}:app/locales/en.json")
    return (tags[-1], json.loads(shown.stdout)) if shown.returncode == 0 else (tags[-1], None)


def newest_sections():
    """The text of the changelog's newest release's Removed and Changed sections."""
    log = (top / "CHANGELOG.md").read_text()
    m = re.search(r"^## \[.*?(?=^## \[|\Z)", log, re.S | re.M)
    newest = m.group(0) if m else ""
    return "\n".join(re.findall(r"^### (?:Removed|Changed)\n(.*?)(?=^### |\Z)", newest, re.S | re.M))


tag, was = last_release()
if was is None:
    print(f"check-locales: no release's en.json to hold the changelog to ({tag or 'no vX.Y.Z tag'}): skipped")
else:
    told = newest_sections()
    families_told = re.findall(r"`([\w.-]+\.)\*`", told)
    words = lambda v: re.sub(r"\s+", " ", re.sub(r"%\{\w+\}", "", v)).strip().lower()
    for k in sorted(set(was) - set(en)):
        # a count of one goes with its key: kept with it, or gone and told with it
        if k.endswith(".one") and (k[: -len(".one")] in en or k[: -len(".one")] in told):
            continue
        if k in GONE:
            continue
        w = words(was[k])
        if k in told or (len(w) >= 8 and w in told.lower()) or any(k.startswith(f) for f in families_told):
            continue
        print(f"en.json: {k} (\"{was[k]}\") was said at {tag} and is gone: name it in CHANGELOG.md's newest Removed or Changed section, or in GONE with why it is no loss")
        bad += 1
    for k in sorted(GONE):
        if k in en:
            print(f"check-locales: GONE lists {k}, which en.json still has: delete it there")
            bad += 1
        elif k not in was:
            print(f"check-locales: GONE lists {k}, which {tag} did not have: delete it there")
            bad += 1
print(f"locales: {len(en)} keys, {said} of them phrases Rust says, {families} by {len(FAMILIES)} listed families: " + ("ok" if not bad else f"{bad} problems"))
sys.exit(1 if bad else 0)
