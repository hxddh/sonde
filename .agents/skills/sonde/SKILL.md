---
name: sonde
description: Use when a program talks to S3 or S3-compatible object storage and is slow, costly, failing or needs a CI gate. sonde records its requests, names the line of code that sent them and the fix, then says whether the fix worked.
---

# sonde

sonde runs a program with its S3 requests recorded, reads them as findings with the line of code and the fix,
and, run again, says what the change did. JSON on stdout, no prompts.

## The loop

1. Record. With no account, `--demo` is a built-in store that answers as S3 does; a real store is `-e NAME`
   (configured with `sonde endpoints add`) or `--url URL`:

   ```sh
   sonde run --demo -o r.sonde -- python3 etl.py
   ```

2. Read the plan:

   ```sh
   sonde show r.sonde -f json
   ```

   `diagnoses[0]` is the next change. Make **every** `diagnoses[0].members[].fix` (its `code` adapted to the
   program, or its `setting`) at that member's `at[].file:line` (`file` is relative to `run.cwd`). Leave a finding
   its diagnosis's `expected` names: the project keeps it on purpose. A fix out of your reach (the input's layout,
   another team's service, the store's setting): leave it, say so in your report, and take the next diagnosis.

3. Run the `verify` command `show` gave, as it is written (it carries sonde's path when `sonde` is not on PATH,
   the store (`-e demo` is `--demo`), `--verdict`, `-o` beside the run, `--since` the run it is of, and
   `--data-dir` when needed):

   ```sh
   sonde run -e demo -o r-2.sonde --force --verdict --since /work/r.sonde -- python3 etl.py
   ```

4. Read the result: `sonde show r-2.sonde -f json`, then `since.verdict` (`better`, `same`, `worse`, `unclear`)
   and `since.findings[].state` (`fixed`, `less`, `more`, `new`, `open`). `since` is null when there is no run
   before; `sinceMissing` says where sonde looked.

## Exit codes

| Command | Codes |
|---|---|
| `run` | the program's own; 64 usage; 70 the command cannot start |
| `run --verdict` | 0 better, 1 worse, 3 the same, 5 not told (the next line says why), 6 the program failed |
| `show` | 0; 64 no such run; 65 not a run |
| `check` | 0 within budget; 1 over budget or baseline; 64 nothing to check (`nothing-to-check`: `sonde check RUN --init`) |

With `-f json`, a failed command writes `{"error": {"code", "message", "hint"}}` on stdout with the same code.

## Safe by default

- From a script with no endpoint configured, `run` refuses (64) rather than use the AWS account its default chain
  finds: say `--demo`, `-e NAME` or `--url URL`.
- `--demo` touches no account. A real store is written to as the program writes it.
- `sonde check --init` writes a `sonde.toml` this run passes, with its limits (`max-requests`, `max-errors`) and its
  findings known: `sonde check` then gates CI, in a new data folder too.

## More

- The loop, every field and exit code: https://github.com/hxddh/sonde/blob/main/docs/agents.md
- Every command and flag: https://github.com/hxddh/sonde/blob/main/docs/cli.md
