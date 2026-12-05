// The tests' programs, written for the shell Run starts them in: sh (macOS, Linux), or cmd.exe on Windows
// (crates/sonde-nsh/src/run.rs). scripts/ui-tests.sh tells the tests which machine runs them (host.env.json, as
// the test's VM has no environment to read it from; committed with none: sh).
//
// cmd.exe's forms hold no double quote: the command reaches cmd.exe as one argument, and its quotes would come
// with a backslash before each (Windows' argument quoting), which cmd.exe does not read as an escape.

import host from "./host.env.json";

export interface Shell {
  /** cmd.exe's forms, not sh's. */
  cmd: boolean;
  /** An environment variable's value. */
  env(name: string): string;
  /** Where output goes to be dropped. */
  sink: string;
  /** A file of the system's temporary folder. */
  temp(name: string): string;
  /** A request header for curl (`-H`), its value without spaces in cmd.exe's form. */
  header(name: string, value: string): string;
  /** curl, signed with the keys sonde gives the program (its proxy refuses anything else), then `args`; as `agent`
   * (`-A`) when one is given. */
  curl(args: string, agent?: string): string;
  /** The demo's store at `path` (`demo/README.md`). */
  url(path: string): string;
  /** A GET of the demo's `key`, its body dropped. */
  get(key: string, ...headers: string[]): string;
  /** Commands one after another, each whatever the one before exited with. */
  seq(...commands: string[]): string;
  /** A pause of `seconds` (cmd.exe's: whole seconds, at least one). */
  pause(seconds: number): string;
  /** `body` `n` times, `pause` seconds after each (cmd.exe pauses a whole second: as many times as fill the same
   * time, at least once). */
  times(n: number, body: string, pause?: number): string;
  /** `body` `first` times while the file `marker` is not there (it is made then), `after` times once it is: the same
   * command, a changed program, from one run to the next. */
  once(marker: string, first: number, after: number, body: string): string;
}

/** The program name a run of this shell's `pause` is said by ("sleep is at work"). */
export const pauseName = (s: Shell) => (s.cmd ? "ping" : "sleep");

export function shell(cmd: boolean): Shell {
  const env = (name: string) => (cmd ? `%${name}%` : `$${name}`);
  const sink = cmd ? "NUL" : "/dev/null";
  const curl = (args: string, agent?: string) => `curl -s ${agent ? `-A ${agent} ` : ""}--aws-sigv4 aws:amz:us-east-1:s3 -u ${env("AWS_ACCESS_KEY_ID")}:${env("AWS_SECRET_ACCESS_KEY")} ${args}`;
  const url = (path: string) => `${env("AWS_ENDPOINT_URL")}/${path}`;
  const header = (name: string, value: string) => (cmd ? `-H ${name}:${value.replace(/ /g, "")}` : `-H '${name}: ${value}'`);
  const pause = (s: number) => (cmd ? `ping -n ${Math.max(1, Math.round(s)) + 1} 127.0.0.1 >NUL` : `sleep ${s}`);
  const loop = (n: number, body: string) => (cmd ? `for /L %i in (1,1,${n}) do @(${body})` : `for i in $(seq ${n}); do ${body}; done`);
  const seq = (...c: string[]) => c.join(cmd ? " & " : "; ");
  return {
    cmd,
    env,
    sink,
    temp: (name) => (cmd ? `%TEMP%\\${name}` : `/tmp/${name}`),
    header,
    curl,
    url,
    get: (key, ...headers) => curl([...headers, `-o ${sink}`, url(`demo/${key}`)].join(" ")),
    seq,
    pause,
    times: (n, body, p) => {
      if (!p) return loop(n, body);
      return cmd ? loop(Math.max(1, Math.ceil(n * p)), seq(body, pause(1))) : loop(n, seq(body, pause(p)));
    },
    once: (marker, first, after, body) =>
      cmd
        ? `(if exist ${marker} (${loop(after, body)}) else (type nul > ${marker} & ${loop(first, body)}))`
        : `if [ -e ${marker} ]; then n=${after}; else n=${first}; touch ${marker}; fi; for i in $(seq $n); do ${body}; done`,
  };
}

/** The machine's shell: cmd.exe where scripts/ui-tests.sh said Windows. */
export const sh = shell(String(host.os ?? "") === "windows");
