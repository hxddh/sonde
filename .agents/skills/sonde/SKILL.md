---
name: sonde
description: Use when a program talks to S3 or S3-compatible object storage and is slow, costly, failing or needs a CI gate. sonde records its requests, names the line of code that sent them and the fix, then says whether the fix worked.
---

# sonde

sonde runs a program with its S3 requests recorded, reads them as findings with the line of code and the fix,
and, run again, says what the change did. JSON on stdout, no prompts.

## The loop

1. Record. With no account, `-e demo` is a built-in store that answers as S3 does (buckets `demo` and
   `demo-large`; a program may create others); a real store is `-e NAME`
   (configured with `sonde endpoints add`) or `--url URL`:

   ```sh
   sonde run -e demo -o r.sonde -- python3 etl.py
   ```

2. Read the plan:

   ```sh
   sonde show r.sonde -f json
   ```

   `diagnoses[0]` is the next change. Make **every** `diagnoses[0].members[].fix` (its `code` adapted to the
   program, or its `setting`) at that member's `at[].file:line` (`file` is relative to `run.cwd`). Leave a finding
   its diagnosis's `expected` names: the project keeps it on purpose. Leave one whose `mend.who` is
   `library`: it is the engine's own. A fix out of your reach (the input's layout,
   another team's service, the store's setting): leave it, say so in your report, and take the next diagnosis.

   No diagnosis, or still slow? `why` says what the run was doing: `why.whole.parts[]` its time from start to exit by state
   (`computing`, `store`, `sleeping`, `threads`, …) and at which lines, `why.paths.nodes[]` which functions led to the requests,
   `why.operations[]` what one commit, read or upload takes and whether that grows.

3. Run the `verify` command `show` gave, as it is written, in the folder the run ran in (`run.cwd`) (it carries
   sonde's path when `sonde` is not on PATH, the store, `--verdict`, `-o` beside the run, `--since` the run it is
   of, and `--data-dir` when needed):

   ```sh
   sonde run -e demo -o r-2.sonde --force --verdict --since /work/r.sonde -- python3 etl.py
   ```

4. Read the result: `sonde show r-2.sonde -f json`, then `since.verdict` (`better`, `same`, `worse`, `unclear`)
   and `since.findings[].state` (`fixed`, `less`, `more`, `new`, `open`, `gone`: not found, but the run did
   other work); `since.change.steps[]` which step got faster or slower. `since` is null when there is no run before; `sinceMissing` says where sonde looked.

Is its data right after a crash, or when two run at once? `sonde run --trial=crash,two-copies -e demo -- …` kills it
after its writes and runs it again, and runs two together; `trials[]` in `show -f json` says what was left
wrong; a `standing` of `unclear` is no pass: it could not be compared.

Is the program right at all? `sonde review r.sonde` prints a case to judge (requests by number, code, output); answer in
the JSON it asks for and hold it to the run: `sonde review r.sonde --answer a.json -f json`. Report claims whose
`standing` is `proven` or `evidence`, never `unproven` ones. After changing the program, run it again and answer
`sonde review new.sonde --since r.sonde`: `review.since.claims[].now` is `gone`, `still` or `unknown`.

## Exit codes

`run --verdict` (what `verify` runs): 0 better, 1 worse, 3 the same, 5 unclear, 6 the program failed. Every other
code, in one table: https://github.com/hxddh/sonde/blob/main/docs/cli.md#exit-codes. With `-f json`, a failed
command writes `{"error": {"code", "message", "hint"}}` on stdout with the same code.

## Safe by default

- From a script with no endpoint configured, `run` refuses (64) rather than use the AWS account its default chain
  finds: say `-e demo`, `-e NAME` or `--url URL`.
- `-e demo` touches no account. A real store is written to as the program writes it.
- `sonde check --init` writes a `sonde.toml` this run passes, with its limits (`max-requests`, `max-errors`) and its
  findings known: `sonde check` then gates CI, in a new data folder too.

## More

- The loop, every field and exit code: https://github.com/hxddh/sonde/blob/main/docs/agents.md
- Every command and flag: https://github.com/hxddh/sonde/blob/main/docs/cli.md
