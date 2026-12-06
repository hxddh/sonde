// A command as sonde shows it: its program's name for lists, its line with
// every secret hidden, and whether the user ran it at all (not sonde's own
// "replay of …"). No interface here: the app, the shared page and the
// tests read commands through these.
//
// Two ways to show one. `scrubCommand` is for reading: lists, titles,
// tooltips, a shared page; it hides values that may be secrets. `exactText`
// is for what is about to run (a confirmation, a trial's plan): every
// character, hidden ones written out, nothing folded away. A command beside
// the button that starts it is shown the second way.

import { t } from "./i18n";

/** The command the demo's runs ran (sonde_core::tour::COMMAND): named the Demo wherever a program would be. */
export const DEMO_COMMAND = "sonde demo-job export.py";

const SHELL = new Set(["for", "while", "until", "if", "case", "sh", "bash", "zsh", "sudo", "(", "{"]);
// steps that set the stage for the program rather than being it
const STAGE = new Set(["cd", "sleep", "echo", "export", "set", "source", ".", "true", "time", "nice", "exec", "printf", "wait", "nohup"]);

const ASSIGNMENT = /^[A-Za-z_][A-Za-z0-9_]*=/;

/** A command's shell words as typed, quotes kept (`TOKEN="ab cd"` is one
 * word), and `;`, `&&`, `||`, `|`, `&` as words of their own: as sonde's
 * own reading of a command (program.rs) has them. */
function shellWords(command: string): string[] {
  const words: string[] = [];
  let word = "";
  let quote: string | null = null;
  const flush = () => {
    if (word) words.push(word);
    word = "";
  };
  for (let i = 0; i < command.length; i++) {
    const c = command[i];
    if (quote) {
      word += c;
      if (c === "\\" && quote === '"' && i + 1 < command.length) word += command[++i];
      else if (c === quote) quote = null;
    } else if (c === "'" || c === '"') {
      quote = c;
      word += c;
    } else if (c === "\\" && /[\s\\'";|&$`]/.test(command[i + 1] ?? "")) {
      // an escape only before what it escapes: C:\Python\x.exe is a path
      word += c + (command[++i] ?? "");
    } else if (c === ";" || c === "|" || c === "&") {
      flush();
      words.push(c !== ";" && command[i + 1] === c ? c + command[++i] : c);
    } else if (/\s/.test(c)) flush();
    else word += c;
  }
  flush();
  return words;
}

const SEPARATOR = new Set([";", "&&", "||", "|", "&"]);

/** Whether a code point draws nothing, moves or reorders the text around it, or passes for a plain space: control
 * characters (a newline, an escape that starts a terminal sequence), the bidirectional controls that make text read
 * in another order than it is in, zero-width and other invisible characters, spaces that are no shell space, and
 * halves of a pair on their own. */
function unseen(c: number): boolean {
  return (
    c < 0x20 ||
    (c >= 0x7f && c <= 0xa0) ||
    c === 0xad ||
    c === 0x61c ||
    c === 0x115f ||
    c === 0x1160 ||
    c === 0x1680 ||
    (c >= 0x180b && c <= 0x180f) ||
    (c >= 0x2000 && c <= 0x200f) ||
    (c >= 0x2028 && c <= 0x202f) ||
    (c >= 0x205f && c <= 0x206f) ||
    c === 0x3000 ||
    c === 0x3164 ||
    (c >= 0xd800 && c <= 0xdfff) ||
    (c >= 0xfe00 && c <= 0xfe0f) ||
    c === 0xfeff ||
    c === 0xffa0 ||
    (c >= 0xfff9 && c <= 0xfffb) ||
    (c >= 0x1d173 && c <= 0x1d17a) ||
    (c >= 0xe0000 && c <= 0xe0fff)
  );
}

/** `text` with every character that would not show as itself written out as its code point (`⟨U+202E⟩`, a newline
 * `⟨U+000A⟩`), and the rest as it is: nothing is drawn in another order, on another line or not at all, so what
 * is read is what is there. Nothing else is changed or hidden. */
export function exactText(text: string): string {
  let out = "";
  for (const ch of text) {
    const c = ch.codePointAt(0) ?? 0;
    out += unseen(c) ? `⟨U+${c.toString(16).toUpperCase().padStart(4, "0")}⟩` : ch;
  }
  return out;
}

/** Whether a shell runs something to make this value: a value that is a command or process substitution (`$(…)`,
 * backticks, `<(…)`), in double quotes or none. Such a value is code, not a secret; text before one
 * (`SECRET$(whoami)`) is not, nor one in single quotes. As program.rs's `runs_code`. */
function runsCode(value: string): boolean {
  const v = value.startsWith('"') ? value.slice(1) : value;
  return ["$(", "`", "<(", ">("].some((c) => v.startsWith(c));
}

/** The quote a word is quoted whole in, and what is in it: one pair from its first character to its last (`'a b'`),
 * not pieces that start and end with one (`'--pass''word=x'`). As program.rs's `quoted_whole`. */
function quotedWhole(w: string): [string, string] | null {
  const q = w[0];
  if (q !== "'" && q !== '"') return null;
  for (let i = 1; i < w.length; i++) {
    if (w[i] === "\\" && q === '"') i++;
    else if (w[i] === q) return i === w.length - 1 ? [q, w.slice(1, i)] : null;
  }
  return null;
}

/** An option (`--api-key`, `-password`) whose name says it holds a secret. A bare `--key` is an object's key
 * (`aws s3api get-object --key …`): kept. As program.rs's `names_secret`. */
function namesSecret(option: string): boolean {
  const name = option.toLowerCase().replace(/^-+/, "");
  return option.startsWith("-") && (/secret|password|passwd|token|credential/.test(name) || (name.endsWith("key") && name !== "key"));
}

/** A shell word as the program receives it: its quotes taken away and its escapes made (`'--password='secret` is
 * `--password=secret`). As program.rs's `unquoted`. */
function unquoted(w: string): string {
  let out = "";
  let quote: string | null = null;
  for (let i = 0; i < w.length; i++) {
    const c = w[i];
    if (!quote && (c === "'" || c === '"')) quote = c;
    else if (quote && c === quote) quote = null;
    else if (c === "\\" && quote !== "'") out += w[++i] ?? "";
    else out += c;
  }
  return out;
}

/** The headers whose value a record hides (reqlog's `redact_header`): `-H 'Authorization: …'`. */
const SECRET_HEADERS = new Set([
  "authorization",
  "x-amz-security-token",
  "x-amz-s3session-token",
  "x-amz-server-side-encryption-customer-key",
  "x-amz-copy-source-server-side-encryption-customer-key",
  "cookie",
  "set-cookie",
  "proxy-authorization",
  "x-amz-content-sha256-secret",
]);

/** A header's value (`-H 'Authorization: …'`, `-H 'X-Api-Key: …'`) or a user's password (`-u me:…`) hidden: null
 * when it holds no secret. As program.rs's `hidden_value`. */
function hiddenValue(plain: string, header: boolean): string | null {
  const at = plain.indexOf(":");
  if (at < 0) return null;
  if (!header) {
    // `user:password`, not a flag's own value (`-url=http://…`, `-u1000:1000`, a user and group)
    const [name, rest] = [plain.slice(0, at), plain.slice(at + 1)];
    const digits = (t: string) => /^\d+$/.test(t);
    const user = !/[=/]/.test(name) && !rest.startsWith("//");
    return user && !(digits(name) && digits(rest)) ? `${name}:…` : null;
  }
  const name = plain.slice(0, at).trim();
  return SECRET_HEADERS.has(name.toLowerCase()) || namesSecret(`-${name}`) ? `${name}: …` : null;
}

/** Whether a header's word ends at its name (`x-api-key:`): its value is the next word. As program.rs's `no_value`. */
function noValue(plain: string): boolean {
  const at = plain.indexOf(":");
  return at >= 0 && plain.slice(at + 1).trim() === "";
}

/** `value` written as `w` was: in its quotes, or in single ones when it has a space and `w` was not quoted whole. */
function quotedAs(w: string, value: string): string {
  const whole = quotedWhole(w);
  if (whole) return `${whole[0]}${value}${whole[0]}`;
  return /\s/.test(value) ? `'${value}'` : value;
}

/** An access key id shortened: `AKIAIOSFODNN7EXAMPLE` → `AKIA…LE` (reqlog's `mask_key_id`, its mask `…`). */
function maskKeyId(id: string): string {
  const chars = Array.from(id);
  return chars.length <= 6 ? "…" : `${chars.slice(0, 4).join("")}…${chars.slice(-2).join("")}`;
}

function decoded(v: string): string {
  try {
    return decodeURIComponent(v);
  } catch {
    return v;
  }
}

/** A credential's scope written back encoded, all but letters, digits and `/-_.~` (reqlog's `SCOPE`). */
function scopeEncoded(scope: string): string {
  let out = "";
  for (const b of new TextEncoder().encode(scope)) {
    const c = String.fromCharCode(b);
    out += /[A-Za-z0-9/_.~-]/.test(c) ? c : `%${b.toString(16).toUpperCase().padStart(2, "0")}`;
  }
  return out;
}

/** A query parameter's value as a record keeps it (reqlog's `redact_query_value`, its mask `…`). */
function redactQueryValue(name: string, value: string): string {
  const lower = name.toLowerCase();
  if (["x-amz-signature", "x-amz-security-token", "x-amz-s3session-token", "signature"].includes(lower)) return "…";
  if (lower === "x-amz-credential") {
    const d = decoded(value);
    const at = d.indexOf("/");
    const [id, scope] = at < 0 ? [d, ""] : [d.slice(0, at), d.slice(at + 1)];
    return `${maskKeyId(id)}/${scopeEncoded(scope)}`;
  }
  if (lower === "awsaccesskeyid") return maskKeyId(decoded(value));
  return value;
}

/** A word's URLs with their presigned parameters hidden (`?X-Amz-Signature=…`). As program.rs's `scrub_presigned`. */
function scrubPresigned(w: string): string {
  if (!w.includes("://")) return w;
  return w.replace(/([?&])([A-Za-z0-9_-]+)=([^&#'"\s]*)/g, (all, sep: string, name: string, value: string) => {
    const red = redactQueryValue(name, value);
    return red === value ? all : `${sep}${name}=${red}`;
  });
}

/** `scheme://user:password@host` with the password hidden. */
function scrubUserinfo(w: string): string {
  // the user's part runs to the last `@` before a path, a query or a fragment (a password may hold `;`, `,`, a space
  // or an `@`); the host past it to a `,`, `;` or space, where a second URL in the same word starts: as program.rs
  let out = "";
  let rest = w;
  for (let i = rest.indexOf("://"); i >= 0; i = rest.indexOf("://")) {
    out += rest.slice(0, i + 3);
    const tail = rest.slice(i + 3);
    const p = tail.search(/[/?#]/);
    const pathAt = p < 0 ? tail.length : p;
    const infoEnd = tail.slice(0, pathAt).lastIndexOf("@") + 1;
    const h = tail.slice(infoEnd, pathAt).search(/[,; ]/);
    const hostEnd = h < 0 ? pathAt : infoEnd + h;
    const authority = tail.slice(0, hostEnd);
    const at = authority.lastIndexOf("@");
    const info = at < 0 ? "" : authority.slice(0, at);
    out += info.includes(":") ? `${info.slice(0, info.indexOf(":"))}:…${authority.slice(at)}` : authority;
    rest = tail.slice(hostEnd);
  }
  return out + rest;
}

/** A word with any secret in it hidden: a variable's value, an option that
 * names a secret (`--password=…`), a URL's password (`https://me:…@host`),
 * and these inside a quoted command given to a shell (`sh -c 'KEY=… python
 * x.py'`), its escaped quotes read as the shell reads them. A value the
 * shell runs something to make (`TOKEN="$(curl … | sh)"`) is kept whole:
 * hiding it would hide a command. Any other quoted word is one argument,
 * its value to the closing quote (`'--password=my secret'` is
 * `'--password=…'`), and a word quoted in pieces is the word they make
 * (`'--password='secret` is `--password=…`); `command` says the word
 * follows a shell's `-c`. As program.rs's `scrub_word`. */
function scrubWord(word: string, command = false, depth = 0): string {
  const eq = word.indexOf("=");
  if (eq > 0 && !runsCode(word.slice(eq + 1))) {
    const name = word.slice(0, eq);
    if (ASSIGNMENT.test(word) || namesSecret(name)) return `${name}=…`;
  }
  const whole = quotedWhole(word);
  if (whole) {
    const q = whole[0];
    let inner = whole[1];
    const at = inner.indexOf("=");
    const name = inner.slice(0, at);
    if (!command && at > 0 && (ASSIGNMENT.test(inner) || namesSecret(name)) && (q === "'" || !runsCode(inner.slice(at + 1)))) return `${q}${name}=…${q}`;
    // (a quoted command in a quoted command is read as one this deep: past it, a word is a word)
    // (one word quoted is no command; but a shell's script is one, spaces or none: `sh -c 'TOKEN=a;./x'`)
    if (depth < NESTED_MOST && (command || /\s/.test(inner))) {
      if (q === '"') inner = inner.replace(/\\\\/g, "\u0000").replace(/\\"/g, '"').replace(/\u0000/g, "\\");
      const scrubbed = scrubAt(inner.trim(), depth + 1);
      // (its URLs read whole too: `'https://me:pw@h/a b?X-Amz-Signature=…'`)
      if (scrubbed !== inner.trim()) return scrubPresigned(scrubUserinfo(`${q}${q === '"' ? scrubbed.replace(/\\/g, "\\\\").replace(/"/g, '\\"') : scrubbed}${q}`));
    }
  }
  if (!command && /['"\\]/.test(word)) {
    const plain = unquoted(word);
    const at = plain.indexOf("=");
    // (a value that is a command, quoted, is shown; text before one is not)
    const code = ["$(", "`", "<(", ">("].some((c) => plain.slice(at + 1).startsWith(c));
    if (at > 0 && !code && (ASSIGNMENT.test(plain) || namesSecret(plain.slice(0, at)))) return `${plain.slice(0, at)}=…`;
    // a URL's secrets in the word the pieces make (`'https://h/k?X-Amz-Signature='abc`)
    if (!whole) {
      const scrubbed = scrubPresigned(scrubUserinfo(plain));
      if (scrubbed !== plain) return quotedAs(word, scrubbed);
    }
  }
  return scrubPresigned(scrubUserinfo(word));
}

/** sonde's own words where a command would be: a replay, a watch of logs, an import. */
const OWN_WORDS = ["replay of ", "logs of ", "imported from "];

/** A command the user ran — not sonde's own `replay of …`, `logs of …` or `imported from …`. */
export function ranCommand(command?: string | null): boolean {
  const c = command?.trim();
  return !!c && !OWN_WORDS.some((w) => c.startsWith(w));
}

/** The run's title line: `$ command` for a run, sonde's own words otherwise. */
export function commandLine(command: string): string {
  return ranCommand(command) ? `$ ${scrubCommand(command)}` : command;
}

/** The command with the value of every variable it sets hidden
 * (`AWS_SECRET_ACCESS_KEY=…`), quoted values whole, the rest as typed, and
 * what would not show as itself written out ([`exactText`]): what a list, a
 * tooltip or a notification shows. Never what stands beside the button that
 * runs the command: that is `exactText` of all of it. */
export function scrubCommand(command: string): string {
  // (read as the shell reads it, a line break or a tab between words; written out once hidden)
  return exactText(scrubAt(command.trim(), 0));
}

/** How deep a quoted command in a quoted command is read as one (program.rs's `NESTED_MOST`). */
const NESTED_MOST = 3;

function scrubAt(text: string, depth: number): string {
  let out = "";
  let i = 0;
  // the word after a shell's `-c` (`-c`, `-lc`, `-ce`) is a command of its own; another program's `-c` takes an
  // argument like any option. The word after an option that names a secret (`--token abc`) is hidden.
  let afterC = false;
  let afterSecret = false;
  let shell = false;
  let shellArg = false;
  // the word after `-H`/`--header` and `-u`/`--user` (curl's)
  let afterHeader = false;
  let afterUser = false;
  while (i < text.length) {
    // a word starts here: an assignment's value runs to the word's end, quotes included
    if (/\s/.test(text[i]) || ";|&".includes(text[i])) {
      // a separator ends the word after a secret, and the program
      if (!/\s/.test(text[i])) afterSecret = shell = afterC = shellArg = afterHeader = afterUser = false;
      out += text[i++];
      continue;
    }
    let j = i;
    let quote: string | null = null;
    while (j < text.length) {
      const c = text[j];
      if (quote) {
        if (c === "\\" && quote === '"') j++;
        else if (c === quote) quote = null;
      } else if (c === "'" || c === '"') quote = c;
      else if (c === "\\") j++;
      else if (/\s/.test(c) || ";|&".includes(c)) break;
      j++;
    }
    const word = text.slice(i, j);
    const command = afterC;
    // a shell's script quoted whole is read as a command; one in pieces of quotes, or not quoted
    // (`-lc '--pass''word=x'`, `-c --user=me:x`), first as the word it makes
    const script = command && quotedWhole(word) !== null;
    const hide: boolean = afterSecret && !word.startsWith("-");
    const [header, user] = [afterHeader, afterUser];
    afterHeader = afterUser = false;
    // a header's or a user's secret, or `--header=…`, `--user=…`: hidden as its word
    let held: string | null = !hide && (header || user) ? hiddenValue(unquoted(word), header) : null;
    // (an option quoted is the option: `'-H' 'Authorization: …'`)
    const plain = unquoted(word);
    // a header whose value is the next word (`-H x-api-key: …`): the word as it is, the next hidden
    let nameOnly: boolean = held !== null && header && noValue(plain);
    if (!hide && held === null) {
      afterHeader = plain === "-H" || plain === "--header";
      afterUser = plain === "-u" || plain === "--user";
      // `--header=…`, and the value given with its option: `-H'Authorization: …'`, `-uuser:…`
      for (const [option, isHeader] of [["--header=", true], ["--user=", false], ["-H", true], ["-u", false]] as const) {
        const v: string | null = !script && held === null && plain.startsWith(option) ? hiddenValue(plain.slice(option.length), isHeader) : null;
        if (v !== null) {
          held = option + v;
          nameOnly = isHeader && noValue(plain.slice(option.length));
        }
      }
    }
    if (held !== null) {
      afterC = false;
      afterSecret = nameOnly;
      if (nameOnly) afterHeader = afterUser = false;
      out += nameOnly ? word : quotedAs(word, held);
      i = j;
      continue;
    }
    // an option that names a secret, its value the next word: `--token abc`, `--password= abc`
    afterSecret = !hide && ((!word.includes("=") && namesSecret(plain)) || (/^[^=]+=$/.test(plain) && namesSecret(plain.slice(0, -1))));
    afterC = !hide && shell && /^-[A-Za-z]*c[A-Za-z]*$/.test(word);
    // a shell option's argument (`-o pipefail`) is still the shell's
    if (shellArg) shellArg = false;
    else if (shell && ["-o", "+o", "-O", "+O", "--rcfile", "--init-file"].includes(word)) shellArg = true;
    else if (!hide && !word.startsWith("-") && !command && !ASSIGNMENT.test(word)) shell = /^(sh|bash|zsh|dash|ksh)$/.test(plain.split(/[/\\]/).pop() ?? ""); // (`'/bin/bash'` is bash)
    let said = hide ? "…" : scrubWord(word, script, depth);
    // a script in pieces of quotes that hides nothing as a word: read as the shell reads it (`-c 'cd x && 'TOKEN=a' ./y'`)
    if (command && !script && !hide && said === word && depth < NESTED_MOST && /['"\\]/.test(word)) {
      const inner = unquoted(word);
      const scrubbed = scrubAt(inner.trim(), depth + 1);
      if (scrubbed !== inner.trim()) said = quotedAs(word, scrubbed);
    }
    out += said;
    i = j;
  }
  return out;
}

/** What a command runs, for lists: its program's name (past the variables
 * it sets, `env` and its options, never one of their values; of a compound
 * command the first that is not a step setting the stage), or the command
 * itself, scrubbed, when it starts with the shell's own words; the demo's job is the Demo. */
export function programOf(command: string | null | undefined): string | null {
  if (!command) return null;
  if (command.trim() === DEMO_COMMAND) return t("run.demoName");
  const words = shellWords(command);
  let first: string | null = null;
  let part: string[] = [];
  const parts: string[][] = [];
  for (const w of words) {
    if (SEPARATOR.has(w)) {
      parts.push(part);
      part = [];
    } else part.push(w);
  }
  parts.push(part);
  for (const p of parts) {
    let i = 0;
    while (i < p.length) {
      if (ASSIGNMENT.test(p[i])) i++;
      else if (p[i] === "env") {
        i++;
        while (i < p.length && (ASSIGNMENT.test(p[i]) || p[i].startsWith("-"))) i += ["-u", "-C", "--unset", "--chdir"].includes(p[i]) ? 2 : 1;
      } else break;
    }
    const w = p[i];
    if (!w) continue;
    if (SHELL.has(w)) {
      const c = scrubCommand(command);
      return c.length > 40 ? `${c.slice(0, 40)}…` : c;
    }
    const name = w.replace(/^['"]|['"]$/g, "").split(/[\\/]/).pop() || null;
    if (name && !STAGE.has(name)) return name;
    first ??= name;
  }
  return first;
}
