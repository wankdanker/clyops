# clyops specification (v1)

This document is the contract every clyops implementation follows. The shared
conformance suite (`spec/conformance/`) checks it byte-for-byte for help text
and completion data, and semantically for JSON output and resolved values.

Language packages keep their own idioms for *how* things are registered, but
the *behavior* below is identical everywhere.

## 0. Registration style

The head of a program is its interface, so registration must stay **one line
per option or argument** in every language: a single call carrying the
variable, names, default, description, group and rule. Multi-line builders or
one-struct-per-option boilerplate defeat the purpose. Each package's README
shows the same demo CLI so the styles can be compared side by side:

```sh
clyops_opt PORT port p 8080 "Server port" Network port                       # Bash
cli.opt('PORT', 'port', 'p', '8080', 'Server port', 'Network', 'port');    // JS / TS
cli.opt("PORT", "port", "p", "8080", "Server port", group="Network", rule="port")  # Python
cli.opt("PORT", "port", "p", "8080", "Server port").group("Network").rule("port"); // Rust
clyops_opt(cli, "PORT", "port", "8080", .short_name = 'p', .description = "Server port", .group = "Network", .rule = "port"); // C
```

C uses a compound-literal macro (`__VA_ARGS__` designated initializers) so
optional fields are named inline; Python uses keyword arguments; Rust chains
optional setters on the same line.

## 1. Model

A CLI is a list of **options**, a list of **positional arguments**, and some
metadata.

### 1.1 Options

| Field | Meaning |
| --- | --- |
| `var` | Variable name. Key in resolved values; also the environment variable consulted for the option, unless `optionEnv` (1.3) names another or none. |
| `long` | Long name without `--`. Unique. |
| `short` | Optional single character without `-`. |
| `default` | See below. |
| `description` | Help text. |
| `group` | Help section. Default `Options`. |
| `validation` | Optional validation rule (section 5). |

The `default` field has three special values:

| `default` | Meaning |
| --- | --- |
| `flag` | Boolean flag. Takes no value. Resolves to `true`/`false`, `false` when unset. |
| `optional` | Not required, no default. Resolves to *unset* (`null`) when not given. |
| `""` (empty) | **Required.** Missing after resolution is an error. |
| anything else | Default value (a string, converted like any other value). |

An **array option** is registered separately (`var`, `long`, `short`,
`description`, `group`, `validation`). Every occurrence appends a value. It is
never required and resolves to an empty list when not given.

### 1.2 Positional arguments

| Field | Meaning |
| --- | --- |
| `name` | Name; also its key in resolved values. |
| `description` | Help text. |
| `default` | `""` means required. |
| `validation` | Optional validation rule. |

A **variadic** argument (`name`, `description`, `validation`) collects every
remaining positional token. It must be registered last, is never required and
resolves to a list.

### 1.3 Metadata

* `description`, `epilog`: help text before the arguments / after the options.
* `config(option, prefixes)`: the named option holds a config file path;
  `prefixes` is a comma-separated list of line prefixes (section 4).
* `configStrict(prefixes)`: a comma-separated list of the config prefixes that
  are the program's own, so a key under them must be one of its options
  (section 4). Each must be one of `config`'s prefixes, so `config` comes first.
  Each call replaces the list.
* `optionEnv(long, NAME)`: the environment variable the option `long` of this
  level reads (step 7 of section 3, and the config path in section 4) is `NAME`
  instead of its `var`; an empty `NAME` makes it read none. Array options and
  the help option read none whatever it says. Calling it again replaces the
  name. An option that isn't registered at this level is an error: `Unknown
  option --NAME for optionEnv`.
* `requireCommand(command, description, installHint)`: an external program
  that must be on `PATH`.
* `pathSearch(long, dirs)`: fallback directories for bare relative values of a
  path option (section 6). Tags the option with the `path` rule if it has no rule.
* `complete(NAME, FN)`: a function that lists the values to offer when
  completing the value option, array option or positional argument `NAME` of
  this level (options are looked up first). It runs only while answering
  `--bash-completion` and `--complete-values` (sections 9.2 and 9.3) and
  does not validate anything. The library applies the prefix, offset and limit
  of a request to the values it returns; registered as *paged*
  (`complete(NAME, FN, paged)`, spelled per language), the completer applies
  them itself. Registering a completer for a name again replaces the earlier
  one, mode included.
* `root`: base directory for default/env path values and relative search dirs.
  Defaults to the current working directory.
* `name`: program name shown in usage. Defaults to the basename of `argv[0]`.
* `effects(EFFECT...)`: what running the program does, for the agents and
  servers that run it on someone's behalf (section 8): `read-only` (changes
  nothing), `idempotent` (running it twice is the same as once), `destructive`
  (deletes or overwrites things) and `network` (talks to the outside world).
  Each call replaces the list; unset means unknown.
* `stdin(description, contentType)` / `stdout(description, contentType)`:
  what the program reads on standard input and writes on standard output.
  `contentType` is a MIME type (`audio/wav`); for stdin it may be a
  comma-separated list of accepted types (`audio/wav,audio/flac`). Undeclared
  stdin means the program doesn't read it; undeclared stdout means text.
* `role(NAME, DIRECTION, description, contentType, schema)`: a stream the
  program writes (`DIRECTION` `out`) or reads (`in`) on a file descriptor
  beyond stdin, stdout and stderr (section 14). The program names what the
  stream carries; the runner that starts it chooses the descriptor. `NAME` is
  one of the well-known `meta`, `progress`, `log` and `result` (section 14) or
  any other name a runner that knows the program agrees on, and matches
  `[A-Za-z][A-Za-z0-9_.-]*`. `schema` is an optional JSON Schema, as JSON text
  or the language's native object, that each document or line matches. Roles
  are listed in registration order.
* Option relationships (1.6) and commands (1.7).

Registering an unknown validation rule, a duplicate long/short name, a
positional argument after a variadic, an unknown effect (`Unknown effect 'E'`),
a relationship naming an option that isn't registered (`Unknown option --NAME
in constraint`) or an `optionEnv` naming one (`Unknown option --NAME for
optionEnv`), a completer for a name that is neither an option nor an argument
of the level (`Unknown option or argument 'NAME' for complete`) or for a flag
(`Flag --NAME takes no value to complete`), mixing commands and positional arguments on one level
(`Cannot mix commands and positional arguments`), a role name
not matching the pattern (`Invalid role name 'R'`), a role registered twice on
a level (`Duplicate role 'R'`) or a direction other than `in` or `out`
(`Unknown role direction 'D'`) or a strict config prefix that isn't a config
prefix (`Strict config prefix 'P' is not a config prefix`) is a programming error,
reported at registration time in the language's usual way (exception, panic, or
a message and exit status 2 in Bash and C), e.g. `Unknown validation rule 'R'
for --NAME`.

### 1.4 Built-in help option

When parsing starts, if no option named `help` exists, implementations register
`var=HELP long=help short=h default=flag group=Global description="Show this
help message and exit"`. The short `-h` is omitted if another option already
uses `h`. It is registered last, so `Global` is the last group unless the user
also used it.

### 1.5 Secret options

An option whose rule is `secret`, or `secret:RULE` for a secret that is also
validated by `RULE` (`secret:string:32-`), holds a secret such as an API key or
a token. Its validation is `RULE` (empty for a bare `secret`) everywhere else;
the secret marking only changes what is shown:

* help prints `config: ***` instead of the value from the config file, and
  adds the annotation `secret` (section 7);
* `valuesJson()` prints `"***"` for a set value (a list of them for an array
  option); the program still reads the real value through the usual accessors;
* the schema marks the option `"secret": true` (section 8), so consumers can
  redact it, keep it out of logs and use a password field.

Values on the command line are visible to other users in `ps`; prefer the
environment or a config file for secrets. Positional arguments can't be secret.

### 1.6 Option relationships

Three registrations, each naming registered long options:

| Registration | Meaning | Error |
| --- | --- | --- |
| `exclusive(A, B, ...)` | at most one of them is given | `Options --A and --B cannot be used together` |
| `requires(A, B, ...)` | when A is given, every other one is too | `Option --A requires --B` |
| `oneOf(A, B, ...)` | at least one of them is given | `One of --A, --B is required` |

(`exclusive` plus `oneOf` over the same options means exactly one.) An option
**is given** when its source is `cli`, `config` or `env` and its value is not
`false` (so `--no-quiet` doesn't count) or an empty list. Defaults never count.
The errors name the first two given options (`exclusive`), the first missing
one (`requires`) or every option (`oneOf`), in the order registered.

### 1.7 Commands

A program can have **commands**, each a nested CLI with its own options,
arguments, metadata and commands of its own: `mytool db migrate --to 3`.
`command(name, description)` registers a command and returns it to register
on. A level has either commands or positional arguments, not both.

* The program's own options (and every ancestor's) are accepted at any depth,
  before and after the command words; a command's options only after its word.
  Register a level's options before its commands: an option of a command that
  reuses a name of an ancestor's option shadows it.
* The **chain** of a run is the selected command, its parent, and so on up to
  the program. The chain's options, in that order, are what is resolved,
  validated, shown in help and printed by `valuesJson()`; its required commands
  and relationships are checked, from the program down. Positional arguments are the selected
  command's. Config files (section 4) are the program's: `config()` is
  registered on the program, and its keys set the chain's options.
* The selected command words are available as `command` (a list, e.g.
  `["db", "migrate"]`; empty when no command was given) through an accessor in
  each language, and in `valuesJson()` under the key `command`.


Tokens are processed left to right. Scanning stops at the first error.

| Token | Behavior |
| --- | --- |
| `--` | Every later token is positional. |
| `--name=value` | Set option `name`. A flag accepts a boolean word (section 5, `bool`) and errors otherwise. |
| `--name` | Flag: set `true`. Otherwise the next token is the value; error if there is none or it starts with `--`. |
| `--no-name` | If an option literally named `no-name` exists, it is that option. Otherwise sets option `name` to `false`; only allowed for flags and for options validated by `bool`, `choice:true,false` or `choice:false,true`. |
| `-` | Positional. |
| `-abc` | Short cluster. For each char: a flag is set `true`; a value option takes the rest of the cluster as its value (`-ofile`), or, if nothing is left, the next token, which must exist and not start with `-`. |
| other | Positional. At a level with commands, the name of the command to descend into (error if there is no such command); otherwise assigned to the next positional argument, or appended to the variadic once reached. |

Array options append on every occurrence; scalar options keep the last value.
Options may appear anywhere, including after the variadic starts.

Error messages:

* `Unknown option: --name` / `Unknown option: -x`
* `Option --name requires an argument` / `Option -x requires an argument`
* `Option --name expects a boolean value, got 'V'`
* `Option --no-name can only be used with flag/boolean options`
* `Unexpected argument: TOKEN`
* `Unknown command: TOKEN`

Options are looked up in the chain selected so far, the deepest command first.

## 3. Resolution pipeline

`run(argv)` performs these steps in order.

1. If `argv` (before any `--`) contains `--help-json-schema`, print the JSON
   schema (section 8) to stdout and exit 0. Likewise `--bash-completion`
   prints completion data (section 9), `--complete-values` lists an input's
   values (section 9.3), and `--completion SHELL` prints the
   shell's completion script (section 9); an unknown or missing shell is an
   error, `Unknown shell 'SHELL' (expected bash, zsh or fish)`, exit 1.
2. Register the built-in help option (1.4), then scan the command line (2).
3. If scanning succeeded and a config option is configured, load the config
   file (4).
4. If the help option was set on the command line, print usage (7) to stdout
   and exit 0, whether or not steps 2–3 failed.
5. If steps 2–3 failed, print the error, then usage to stderr, and exit 1.
6. If scanning ended at a level with commands, that is an error:
   `Missing command`. Positional arguments not given take their default. The
   first one without a default is an error: `Missing required positional
   argument: NAME`.
7. Options not set by the command line or config take, in order, the
   environment variable the option reads (if set and non-empty), then the
   default. That variable is named `var`, or what `optionEnv` (1.3) set; an
   option `optionEnv` gave an empty name, and every array option, ignores the
   environment.
8. Path options and arguments are resolved (6).
9. Values are validated and converted (5): options in registration order, then
   positional arguments. Empty strings are not validated. Each list element is
   validated.
10. Required commands are checked. If any is missing, print
    `Missing required command(s): a, b` and, for each, a line
    `  CMD - DESCRIPTION` plus `    Install: HINT` when a hint exists; exit 1.
11. Required options (`default` `""`) still empty are an error:
    `Missing required argument(s): --a --b`, then usage to stderr, exit 1.
12. Option relationships (1.6) are checked, in the order registered, from the
    program down the chain. The first that fails is an error, then usage to
    stderr, exit 1.

Errors in steps 6–9 print the error and usage to stderr and exit 1. Usage is
always that of the selected command.

Precedence is therefore **command line > config file > environment > default**.

Flags read from config or the environment accept boolean words; any other
value is an error: `Config value for --name must be a boolean, got 'V'` /
`Environment variable NAME must be a boolean, got 'V'`, `NAME` being the
variable read.

Every implementation also offers a non-exiting `parse` that returns the error
instead, and accessors:

* `source(long)`: one of `cli`, `config`, `env`, `default`, `unset`.
* `isSet(long)`: source is `cli`.
* `isExplicitlySet(long)`: source is `cli`, `config` or `env`.

## 4. Config files

Line-oriented, UTF-8. For each line (trailing `\r` removed):

* Blank lines and lines whose first non-space character is `#` are skipped.
* `@include PATH` (leading whitespace allowed, optional surrounding quotes)
  reads another file in place. Relative paths are relative to the including
  file. Includes nest at most 10 levels below the config file (`Config
  include depth exceeded (10) while processing: PATH`); a file including itself
  directly or indirectly is an error (`Circular config include detected:
  PATH`). Including the same file again elsewhere is not circular: its lines
  apply again at that point.
* `@include? PATH` is an optional include: the same, except that when nothing
  exists at `PATH` (its directory may be missing too) the line is skipped
  instead of failing. Only a missing path is skipped: a directory, a broken
  symlink or an unreadable file is still an error, so a file that is there
  can't be dropped by mistake. The included file is read like any other: its
  own `@include` lines are required, and cycles, the depth limit and invalid
  values are still errors.
* Otherwise, if the line starts with one of the prefixes (first match wins;
  an empty prefix list matches every line), the rest must contain `=`. The key
  is the trimmed text before the first `=` with any leading `--` removed; the
  value is the trimmed text after it. Lines without `=` are skipped.

Later lines override earlier ones, so values after an `@include` override the
included file and values before it are overridden by it.

Keys that are not registered long option names are ignored, which lets several
programs share one file through different prefixes. Strictness is opt-in: a
prefix the program declares strict (`configStrict`, 1.3) is its own, so a key under it that isn't
an option is an error, wherever it is in the include chain: `Unknown config key
'KEY' (prefix PREFIX is strict) at FILE:LINE`, with `KEY` as read (without a
leading `--`) and `LINE` counted from 1. Use a strict prefix for one program's
own keys, where a misspelled key would otherwise do nothing, and keep prefixes
several programs read permissive. A key sets an option only
if the command line did not set it. Array options receive a one-element list.

The config path is the config option's command-line value, else its
environment variable, else its default. It is skipped when empty or the literal
`disabled`. It is resolved against the current directory (falling back to the
option's search dirs, section 6) and the resolved absolute path is stored back
in the config option. A missing file is an error: `Config file not found: PATH`,
and so is one that can't be read: `Config file not readable: PATH`. Both apply to
included files too.

## 5. Validation rules

`NAME` in messages is `--long` for options and the argument name for
positional arguments. Typed implementations convert values as shown in the
*Type* column; Bash keeps strings.

| Rule | Accepts | Type | Help text | Error |
| --- | --- | --- | --- | --- |
| `int` | `^-?[0-9]+$` | integer | `integer` | `NAME must be an integer, got 'V'` |
| `int:MIN-MAX`, `int:MIN-`, `int:-MAX` | int within bounds | integer | `integer: MIN-MAX`, `integer: >=MIN`, `integer: <=MAX` | `NAME must be >= MIN, got V` / `NAME must be <= MAX, got V` |
| `float` | `^-?[0-9]*\.?[0-9]+$` | number | `number` | `NAME must be a number, got 'V'` |
| `float:MIN-MAX` etc. | float within bounds | number | `number: MIN-MAX` etc. | as int |
| `string` | anything | string | `text` | |
| `string:MIN-MAX`, `string:MIN-`, `string:-MAX` | length in bounds | string | `text: MIN-MAX chars`, `text: >=MIN chars`, `text: <=MAX chars` | `NAME must be at least MIN characters, got LEN` / `NAME must be at most MAX characters, got LEN` |
| `string:N` | length exactly N | string | `text: N chars` | `NAME must be exactly N characters, got LEN` |
| `choice:a,b,c` | exact match | string | `choices: a, b, c` | `NAME must be one of: a, b, c, got 'V'` |
| `path` | anything (marks a path) | string | `path` | |
| `file:exists` | regular file | string | `existing file` | `NAME file does not exist: V` |
| `file:readable` | readable path | string | `readable file` | `NAME file is not readable: V` |
| `file:writable` | writable file, or missing file in writable dir | string | `writable file` | `NAME file is not writable: V` / `NAME directory is not writable: DIR` |
| `dir:exists` | directory | string | `existing directory` | `NAME directory does not exist: V` |
| `dir:writable` | writable directory | string | `writable directory` | `NAME directory does not exist or is not writable: V` |
| `file:executable` | a program: a bare name found on `PATH`, or a path to an executable regular file | string | `executable` | `NAME is not an executable: V` |
| `ip` | IPv4 dotted quad or IPv6-ish hex groups | string | `IP address` | `NAME must be a valid IP address, got 'V'` |
| `hostname` | RFC 1123 labels | string | `hostname` | `NAME must be a valid hostname, got 'V'` |
| `url` | `^https?://[a-zA-Z0-9.-]+(:[0-9]+)?(/.*)?$` | string | `URL` | `NAME must be a valid URL, got 'V'` |
| `port` | integer 1–65535 | integer | `port: 1-65535` | `NAME must be a valid port (1-65535), got 'V'` |
| `email` | `^[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}$` | string | `email address` | `NAME must be a valid email address, got 'V'` |
| `uuid` | 8-4-4-4-12 hex | string | `UUID` | `NAME must be a valid UUID, got 'V'` |
| `json` | one JSON value (below) | string | `JSON` | `NAME must be valid JSON, got 'V'` |
| `json:SCHEMA` | as `json`; `SCHEMA` is for tooling (below) | string | `JSON: SCHEMA`, or `JSON` when `SCHEMA` is inline | as `json` |
| `bool` | `true false yes no 1 0 on off` (any case) | boolean | `true/false, yes/no, 1/0, on/off` | `NAME must be a boolean (true/false, yes/no, 1/0, on/off), got 'V'` |
| `date:YYYY-MM-DD` | `^[0-9]{4}-[0-9]{2}-[0-9]{2}$` | string | `date: YYYY-MM-DD` | `NAME must be in YYYY-MM-DD format, got 'V'` |
| `regex:PATTERN` | pattern found anywhere in value | string | `pattern: PATTERN` | `NAME does not match required pattern, got 'V'` |

`file:executable` names a program to run. A *bare name* (no `/`, nor `\` on
Windows) is looked up in each `PATH` directory in order, skipping empty
entries; it passes when one holds an executable regular file of that name.
Otherwise the value is a path, and passes when it is an executable regular
file. Symlinks are followed, and *executable* means the current user may run
it (`access(X_OK)`); Windows has no such bit, so there it means a regular file
that exists, and a bare name is also tried with each extension in `PATHEXT`
(`ffmpeg` finds `ffmpeg.exe`). A bare name stays as given (`ffmpeg`, not
`/usr/bin/ffmpeg`), so it is found on `PATH` again when the program runs and a
config file naming it works on every machine.

`json` accepts exactly one JSON value (RFC 8259): an object, array, string,
number, `true`, `false` or `null`, with optional whitespace (space, tab, line
feed, carriage return) around it and between tokens. The value stays the text
as given; the program parses it. Every implementation checks the grammar
itself, so they agree on the edges:

* numbers are `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?`, so `NaN`,
  `Infinity`, `+1`, `01`, `1.` and `.5` are rejected;
* strings use double quotes; a character below U+0020 must be escaped, and the
  escapes are `\" \\ \/ \b \f \n \r \t` and `\u` with four hex digits
  (surrogate pairing is not checked). Other bytes are taken as they are;
* comments, trailing commas, single quotes and anything after the value are
  rejected;
* nesting deeper than 512 arrays and objects is rejected.

`json:SCHEMA` names the JSON Schema the value should match, for the tooling
that reads `--help-json-schema` (section 8): servers and agents validate input
against it (section 13), and documentation can show it. The program itself
checks only the `json` grammar. `SCHEMA` is one of:

* inline JSON Schema, when it starts with `{`: `json:{"type":"object"}`. It
  must be valid JSON (an unknown rule otherwise);
* a URL, when it starts with a scheme (`^[A-Za-z][A-Za-z0-9+.-]+:`, as in
  section 6): `json:https://example.com/event.json`. It becomes
  `{"$ref": "URL"}`; the program never fetches it (a server may, section 13);
* otherwise a path to a JSON Schema file, relative to `root` (lexically, as in
  section 6) unless absolute. It is read only when `--help-json-schema` runs.
  A file that can't be read or isn't valid JSON gives the warning
  `NAME schema is not a readable JSON file: PATH` (`PATH` resolved) on stderr,
  and the schema is `null`; the program still answers, so tooling that probes
  it keeps working.

Bounds are non-negative decimal numbers. Regex patterns should stay within the
POSIX ERE subset that every engine (Bash `=~`, JS, Python `re`, Rust `regex`,
C `regcomp`) agrees on. The exact regexes for `ip` and `hostname`:

```
ip:       ^([0-9]{1,3}\.){3}[0-9]{1,3}$   or   ^([0-9a-fA-F]{0,4}:){1,7}[0-9a-fA-F]{0,4}$
hostname: ^[a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?(\.[a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)*$
uuid:     ^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$
```

## 6. Path resolution

Options and arguments whose rule is `path`, `file:*` or `dir:*` are resolved to
absolute paths before validation, except a bare name under `file:executable`
(section 5), which is a program on `PATH` and stays as given. Resolution is lexical (`.` and `..` are
collapsed, symlinks are not followed).

These values pass through unchanged: empty, `-`, `disabled`, `optional`,
absolute paths, and anything starting with a scheme (`^[A-Za-z][A-Za-z0-9+.-]+:`,
e.g. `https://…`, `pulse:…`).

The base directory depends on where the value came from:

| Source | Base |
| --- | --- |
| command line, positional arguments | current working directory |
| config file | directory of the file that contained the line |
| environment, default | `root` |

For options with search dirs: a *bare* relative value (not `.`, `..`, and not
starting with `./` or `../`) that does not exist under the base is looked up in
each search dir in order; the first that contains it wins. If none does, the
base-relative path is used so that errors name the path the user expects.
Search dirs themselves are resolved against `root`. Positional arguments have
no search dirs.

## 7. Help text

Output is a sequence of sections joined by a single blank line, ending with a
newline. Lines have no trailing whitespace.

`MAXW` is the integer in `CLYOPS_MAX_WIDTH`, else `100`.

Help is that of the selected command (1.7): `mytool db --help` describes
`db`.

1. **Usage line:** `Usage: NAME` (for a command, the program name and the
   command words: `Usage: mytool db migrate`) then ` <command>` at a level with
   commands, or per positional argument ` <name>` (required), ` [<name>]` (has
   default) or ` [<name>...]` (variadic), then ` [OPTIONS]`.
2. **Description** (if any), word-wrapped at `MAXW`.
3. **Input and output** (if declared): `Input: DESCRIPTION (TYPE)` and
   `Output: DESCRIPTION (TYPE)` lines, then one line per role in registration
   order, `Input [NAME]: DESCRIPTION (TYPE)` or `Output [NAME]: DESCRIPTION
   (TYPE)`. An empty description or type is left out.
4. **`Commands:`** (if any), one row per command: its name and description.
5. **`Positional Arguments:`** (if any), one row per argument.
6. **`Required Commands:`** (if any) of the chain, from the program down, one
   row per command. Label
   is `CMD [installed]` or `CMD [not found]`; text is the description followed
   by ` (HINT)` when a hint exists.
7. One section per option group of the chain's options, in order of first
   appearance, headed `GROUP:`, one row per option in registration order.
8. **Epilog** (if any), verbatim with trailing newlines removed.

Option labels are `-s, --long` or `    --long` (four spaces when there is no
short), followed by `=<value>` unless the option is a flag.

The description column `INDENT` is `clamp(L + 4, 32, 50)` where `L` is the
longest option label or command name. A row is `"  " + label`, padded with spaces to `INDENT`
(or followed by one space if it is already that long), then the text wrapped
at `max(20, MAXW - INDENT)` with continuation lines indented by `INDENT`
spaces.

Row text is the description followed by ` (A, B, …)` when there are
annotations:

* Arguments: `variadic`; `default: D`; `accepts: HELP` (section 5 help text).
* Options: `required` (default `""`); `multiple` (array); `secret`;
  `config: V` (the config file has the key; `config: ***` for a secret);
  `default: D` (a real default, not for flags or `optional`); `accepts: HELP`;
  then per relationship it is in (1.6): `conflicts with: --B, --C` (the other
  options of an `exclusive`), `requires: --B, --C` (when it is the first option
  of a `requires`) and `one of: --A, --B` (every option of a `oneOf`).

Word wrapping keeps existing line breaks, splits words on whitespace, and
greedily fills lines to the width (a single word longer than the width gets a
line of its own).

## 8. JSON schema (`--help-json-schema`)

```json
{
  "clyops": 1,
  "script": "NAME",
  "description": "…",
  "epilog": "…",
  "arguments": [
    { "name": "", "description": "", "required": true, "isVariadic": false, "default": "", "validation": "",
      "schema": null, "dynamic": false }
  ],
  "options": [
    { "name": "", "shortName": "", "variableName": "", "env": "", "description": "", "default": "",
      "group": "", "type": "string", "isFlag": false, "isArray": false, "required": false,
      "validation": "", "choices": [], "schema": null, "dynamic": false }
  ],
  "config": { "option": "config", "prefixes": ["demo:", "shared:"] },
  "requiredCommands": [
    { "command": "", "description": "", "installHint": "" }
  ],
  "effects": ["read-only"],
  "constraints": [
    { "type": "exclusive", "options": ["json", "quiet"] }
  ],
  "stdin": { "description": "", "contentType": "" },
  "stdout": null,
  "roles": [
    { "name": "meta", "direction": "out", "description": "", "contentType": "", "schema": null }
  ],
  "commands": [
    { "name": "", "description": "", "epilog": "", "arguments": [], "options": [],
      "requiredCommands": [], "effects": [], "constraints": [], "stdin": null, "stdout": null,
      "roles": [], "commands": [] }
  ]
}
```

`default` is `"false"` for flags and `""` for `optional`. `env` is the
environment variable the option reads (step 7 of section 3): its
`variableName` or the name `optionEnv` (1.3) gave it, or `null` for array
options, the help option (1.4) and options `optionEnv` gave an empty name,
which read none. Help text doesn't list variables; tools that write documentation
from the schema, such as `clyops-doc` (section 15), do. A consumer reading the
output of an older version without `env` treats it as `variableName`, or
`null` for those two. `type` is
`boolean` (flags and `bool`), `integer` (`int*`, `port`), `number` (`float*`),
`choice` (`choice:*`), `path` (`path`, `file:*`, `dir:*`) or `string`.
`choices` lists the `choice:` values. `schema` is the JSON Schema of a
`json:SCHEMA` rule (section 5), as given inline, `{"$ref": "URL"}` or the
file's JSON as written, and `null` for every other rule (or a file that
couldn't be read); a consumer reading the output of an older version without
`schema` treats it as `null`. `dynamic` is `true` when a completer is
registered (`complete`, 1.3): the program can list values at completion time
that `choices` doesn't hold, and still accepts any value its rule does; a
consumer reading the output of an older version without `dynamic` treats it as
`false`. Options also have `"secret"` (1.5).
`config` is the declared config file (1.3, section 4): `option` the long name
of the option holding its path and `prefixes` the line prefixes in the order
given (empty when every line is read), or `null` when the program declares
none. It is the program's alone, so commands don't have it; a consumer reading
the output of an older version without `config` treats it as `null`.
`strict` lists the strict prefixes (1.3) in the order given, empty when there
are none; a consumer reading the output of an older version without it treats
it as empty.
`effects` lists the declared effects (1.3) in the order given; `constraints`
the relationships (1.6) in registration order, `type` being `exclusive`,
`requires` or `oneOf` and `options` the long names; `stdin` and `stdout` are
`null` unless declared. `roles` lists the declared roles (1.3) in
registration order, `schema` being `null` when not given; a consumer reading
the output of an older version without `roles` treats it as empty. `commands` holds each command (1.7) with the same
fields as the program, `name` in place of `clyops` and `script`, and only its
own options. Output is indented with two spaces. [schema.json](schema.json) is the formal JSON Schema of this output.

## 9. Completion data (`--bash-completion`)

Tab-separated records, one per line, after a header line `#clyops-completion 1`:

```
opt  --LONG  -S|-  flag|value  KIND  VALUES|-  DESCRIPTION
arg  NAME    single|variadic   KIND  VALUES|-  DESCRIPTION
```

The scripts call `prog --bash-completion -- WORD...` with the words typed
after the program name, up to the word being completed. A program built on a
clyops library ignores them. A dispatcher (section 12) uses them to answer for
the subcommand being typed, with two more records:

```
skip  N                  the first N words are subcommand names; complete as if the line started after them
cmd   NAME  DESCRIPTION  a subcommand that can be typed at this position
```

A program with commands (1.7) answers like a dispatcher: it follows the words
through its commands, stopping at the first that isn't one, and prints
`skip N` (the command words followed), then a `cmd` record per command of
that level, then the `opt` records of the chain and the `arg` records of the
selected command. A word that is neither an option nor a command where one
is expected gives only the header.

Tabs and newlines inside descriptions become spaces. Each flag is followed by a
`--no-LONG` record (`-`, `flag`, `none`, `-`). Value options validated by
`bool` or `choice:true,false`/`choice:false,true` are also followed by a
`--no-LONG` flag record.

| Rule | Kind | Values |
| --- | --- | --- |
| `file:executable` | `command` | search dirs joined by `:` |
| `path`, other `file:*` | `file` | search dirs joined by `:` |
| `dir:*` | `dir` | search dirs joined by `:` |
| `choice:*` | `choice` | the choices, comma-separated |
| `bool` | `choice` | `true,false` |
| `hostname`, `ip` | `host` | |
| `int*`, `float*`, `port`, `uuid`, `url`, `email`, `json`, `json:*`, `date:*`, `regex:*`, `string*` | `none` | |
| none | `default` | |

### 9.1 Shell completion scripts

Every program can install its own completion. `--completion bash|zsh|fish`
prints a script that registers completion for the program's name:

```sh
eval "$(prog --completion bash)"                                   # ~/.bashrc
eval "$(prog --completion zsh)"                                    # ~/.zshrc (after compinit)
prog --completion zsh > "${fpath[1]}/_prog"                        # or install for autoload
prog --completion fish > ~/.config/fish/completions/prog.fish      # fish
```

The scripts are the templates in `spec/completions/` with `__CLYOPS_PROG__`
replaced by the program name and `__CLYOPS_FUNC__` by the name with every
character outside `[A-Za-z0-9_]` replaced by `_`. Each package embeds the same
templates (`tools/sync-completions.py`), so the output is byte-identical across
languages. At completion time the scripts run `prog --bash-completion` and use
the records above, so they never go stale:

* option names, short and long, with descriptions (zsh, fish);
* option values by kind: choices, files and directories (including the
  option's search dirs), commands on `PATH` (and files once the word has a
  `/`), host names;
* positional arguments by position, skipping options and their values, with
  the variadic argument repeating.
* words and values containing `:` or `@`: bash's readline splits words at
  the characters in `COMP_WORDBREAKS`, so the bash script joins the pieces no
  whitespace separates (except around the `=` of `--opt=VALUE`) and offers
  each value without the part before the word's last such character, which
  readline keeps.

`tools/test-completions.sh` drives the scripts in real bash, zsh and fish.

### 9.2 Dynamic values

A completer (`complete(NAME, FN)`, 1.3) lists values the program only knows
when they are asked for, such as the instances registered in a directory or the
distinct values of a database column. It is called only while answering
`--bash-completion` or `--complete-values` (9.3), never for a normal run, help
or the schema, with a **request** of four fields:

| Field | Meaning |
| --- | --- |
| `words` | the words after `--` that follow the `skip` words (all of them when there is no `skip`), so it can look at what was typed before |
| `prefix` | the text being completed; empty for `--bash-completion` |
| `limit` | the most values wanted; `0` means no limit |
| `offset` | how many matching values to skip |

It returns a list of strings. Bash passes `words` as the function's arguments
and the rest in the exported variables `CLYOPS_COMPLETE_PREFIX`,
`CLYOPS_COMPLETE_LIMIT` and `CLYOPS_COMPLETE_OFFSET`, and the function prints
one value per line. Other languages pass one request value (an object, struct
or record). A completer must not write to standard output, except in Bash,
where that is how it returns.

**Who pages.** A completer is registered in one of two modes:

* **Library-paged** (the default): the completer may return every value. It is
  called with `prefix`, `offset 0` and `limit 0`. The library keeps the values
  that start with `prefix` (compared exactly, case-sensitive), then skips
  `offset` of them and keeps `limit`.
* **Completer-paged** (`complete(NAME, FN, paged)`, spelled per language,
  1.3): the completer promises to apply `prefix` (matching however it likes,
  for example a substring or a case-insensitive match), `offset` and `limit`
  itself, for example in an SQL query. It is called with `limit` one more than
  wanted, so the library can tell whether more remain; the library only
  truncates.

In both modes the library first drops values that aren't strings, are empty or
repeat an earlier one. The result is the kept values and `more`: whether
values beyond `limit` were left out.

**Completion records.** For `--bash-completion` the request is `prefix ""`,
`offset 0` and `limit 1000`, and the library also drops values containing a
comma, space, tab, carriage return or line feed, because the completion scripts
split on them. The record's kind becomes `choice` and its values the kept
values comma-joined in order; an empty list gives values `-`, offering
nothing. The shell filters them by what is being typed. When the completer
fails (throws, panics, returns an error, or in Bash exits with a non-zero
status) the record keeps the kind and values of its rule (the table above).
The completion scripts discard standard error.

A completer runs on every completion request, for every record that has one,
so it should be quick and change nothing. It doesn't change parsing: the value
is validated by the option's rule as usual, so a program that only accepts the
listed values checks that itself after `run`.

### 9.3 Listing values (`--complete-values`)

Tooling (the HTTP API, MCP server and web runner) asks a program for one input's
values with

```
prog --complete-values NAME PREFIX LIMIT OFFSET [-- WORDS...]
```

handled like `--bash-completion`, before parsing, when it appears before any
`--`. All four slots are required; `PREFIX` may be empty. `WORDS` are followed
through the commands as for `--bash-completion` (section 9), and `NAME` is an
option of the selected command's chain (the nearest level first) or an argument
of the selected command. The completer gets the request of 9.2 with `LIMIT` and
`OFFSET`, and values are kept as 9.2 says, **including** values with commas or
whitespace. The program prints one line of JSON to stdout and exits 0:

```json
{"values":["alpha","beta gamma"],"more":true}
```

Errors are logged (section 11) and exit with status 1:

* `LIMIT and OFFSET must be integers (LIMIT >= 1)` when `LIMIT` isn't an
  integer of at least 1 or `OFFSET` isn't a non-negative integer (both written
  in decimal digits only), when either is more than 1000000000, or when a slot
  is missing. The bound keeps the limit a paged completer is asked for (one
  more) within a 32-bit integer in every language;
* `No completer for 'NAME'` when `NAME` has no completer at the selected
  command, including when the words don't reach a command that takes options;
* `Completer for 'NAME' failed` when the completer fails.

## 10. Resolved values as JSON

`valuesJson()` returns an object keyed by option `var` (the chain's options,
section 1.7, each level in registration order, including `HELP`) then argument
name, then `command` for a program with commands. Flags are booleans; values validated by
`int*` and `port` are integers, `float*` numbers, `bool` booleans; everything
else is a string. Array options and variadics are lists. Unset values are
`null`. Set secrets (1.5) are `"***"`.

## 11. Logging

Every package ships the same helpers: `info`, `warn`, `error`, `success`,
`die(code, message)`. Each writes `YYYY-MM-DD HH:MM:SS [LEVEL] MESSAGE` to
stderr, where `LEVEL` is `info`, `warning`, `error`, `success` or `error` (for
`die`). The level is colored only when stderr is a terminal and `NO_COLOR` is
unset. Setting `CLYOPS_SILENT=true` (or the package's silent switch) suppresses
everything except `die` and parse errors.

## 12. Dispatchers (`clyops-dispatch`)

A dispatcher turns a directory of tools into one command with nested
subcommands. It is a definition file whose shebang runs `clyops-dispatch`:

```
#!/usr/bin/env clyops-dispatch
description: mytool toolchain
ignore: lib, docx
```

Without a definition file, `clyops-dispatch --root DIR [--name NAME] ...` does
the same for `DIR`, named `NAME` (default: the directory's name); `DIR/.clyops`
supplies `description` and `ignore`. This suits a shell alias or function:

```sh
alias mytool='clyops-dispatch --root ~/mytool/scripts --name mytool'          # bash, fish
mytool() { clyops-dispatch --root ~/mytool/scripts --name mytool "$@"; }       # zsh, bash, fish
```

zsh expands aliases before completing, so there the function form is needed.
With `--root`, `--completion` prints a script that calls
`clyops-dispatch --root DIR --name NAME` instead of the typed program name, which
an alias would not resolve inside the script.

Lines are `key: value`; blank lines and `#` comments are ignored, and unknown
keys are errors. Keys: `description` (help text), `dir` (tools directory,
relative to the definition; default: the definition's directory), `ignore`
(comma-separated names to leave out), and `allow` and `deny`
(comma-separated tool patterns that servers such as clyops-api and
clyops-mcp apply, section 13; the dispatcher accepts and ignores them). The definition's real path (symlinks
resolved) locates the tools, so it can be symlinked into `PATH`; the name it is
run by is the program name.

**The tree.** In each directory, ignoring hidden entries:

* an executable file is a **command** named after its file name without the
  last extension (`media-to-pcm.sh` → `media-to-pcm`); the first in sorted
  order wins when two share a name;
* a subdirectory containing at least one command (at any depth) is a **group**
  with the same name, and shadows a command of that name. An optional
  `.clyops` file in it accepts `description` and `ignore`.

`prog a b c ARGS...` follows `a` and `b` through groups and runs command `c`
with `ARGS` (replacing the process on Unix), in the caller's directory.

**Help.** `prog`, `prog --help` and `prog GROUP [--help]` print:

```
Usage: prog GROUP... <command> [args...]

DESCRIPTION

Groups:
  NAME   DESCRIPTION
Commands:
  NAME   DESCRIPTION
Global:
  -h, --help                Show this help message and exit
      --completion=<value>  Print a completion script for bash, zsh or fish
      --each                Run a command for each record of a file (--each --help)

Run 'prog GROUP... <command> --help' for a command's options.
```

laid out like section 7. A command's description is the first line of the
`description` in its `--help-json-schema` output; a nested dispatcher's is
read from its definition. Descriptions are cached in
`$XDG_CACHE_HOME/clyops-dispatch/` (else `~/.cache`) until the file's size or
modification time changes. `prog GROUP --list` prints the names at that level.
An unknown command or option is an error (`Unknown command: X`), followed by
the help on stderr, exit 1.

**Which programs are run.** Describing or completing a command executes it.
The check exists to avoid running arbitrary executables with an unknown flag,
which could do real work. A comment, string, URL or passing mention of clyops
is not an opt-in. Only these conservative source patterns qualify:

* a line sourcing `clyops.sh` with `source` or `.`, including quoted paths;
* a Python `import clyops` or `from clyops` statement;
* JavaScript/TypeScript `require('clyops…')` or `import … from 'clyops…'`
  (also side-effect imports and local `…/clyops.cjs`, `.js`, `.mjs`, `.ts` paths);
* an exact standalone `# clyops-tool` or `// clyops-tool` comment in the first
  ten lines, for wrappers or loaders that don't match these patterns;
* `#clyops-completion` embedded in a binary (a file with NUL bytes, without
  a shebang); or a shebang naming `clyops-dispatch` (nested dispatchers).

Comments and quoted documentation, including multiline strings and shell
here-documents, are skipped. This is conservative source inspection, not a
proof of program behavior: opting in asserts that the program handles the
probe flags without doing work. A schema probe has a five-second timeout and
must return a schema with `"clyops": 1`. Schemas/descriptions are cached by
file stamp, so hot reload only probes changed tools. Other executables are
listed by the dispatcher without a description and complete file names;
API/MCP servers don't offer them as tools.

**Completion.** `prog --completion SHELL` prints the section 9.1 script for the
dispatcher's name. `prog --bash-completion -- WORD...` follows the words like
running does:

* at a group: `skip N` (the group words) and a `cmd` record per entry, plus
  `--help`, `--completion` and `--each` option records (`--each` as a flag);
* after a leading `--each`: `skip 1` and `clyops-each`'s own records;
* at a command: `skip N` (the words up to and including the command) followed
  by the command's own records from `COMMAND --bash-completion -- REST...`; a
  nested dispatcher's `skip` is added to N;
* at an unknown word: only the header.

## 13. JSON input (`toArgv`)

Programs that run clyops tools on someone else's behalf (an API, an MCP
server, a job engine) take the input as a JSON object and turn it into a
command line using the tool's `--help-json-schema` (section 8). The reference
implementation is `toArgv` in [clyops-tools](../packages/tools).

**Keys.** An option or argument is matched by the first key present among:
its name with `-` replaced by `_` (`dry_run`), its literal name (`dry-run`),
and, for options, its `variableName` in lower case (`dry_run`). Keys that
match nothing are reported back to the caller, which decides whether that is
an error. A `null` value is the same as leaving the key out.

**Options** keep schema order:

* a flag (`isFlag`, unless its choices are `true,false`) becomes `--name` when
  the value is `true` or one of `true 1 yes on` (any case), and `--no-name`
  when the value is `false` or one of `false 0 no off` (any case), so `false`
  overrides a config file or environment variable. Flag values are rendered
  before validation; other strings or shapes are input errors, never silently
  false. Absent `null`/`undefined` inputs are still skipped;
* any other option becomes `--name VALUE`, repeated for each element when the
  value is an array (array options);
* values are strings as given, numbers and booleans in their JSON spelling,
  objects as JSON text;
* a `json` or `json:SCHEMA` input takes any JSON value: a string is passed as
  given (it is the JSON text), anything else as its JSON text. An array given to a `json`
  option that is not an array option, or to a `json` argument that is not
  variadic, is one value, not a list.

**Positionals** come first by default, without an option terminator, so
legacy wrappers taking their input as `$1` work too. When any positional
starts with `-`, all positionals instead follow the options and `--`, so
none can be read as an option. A caller can request positionals last with
`toArgv(schema, input, { positionals: 'last' })`; it emits `--` only for dash
values in that order too. Explicit positional arrays remain supported, with
`positionalsOrder: 'first' | 'last'` to set their order. Jobs configure this
with a function's `positionals_order`, and API/MCP servers expose
`--positionals-order` (or `positionalsOrder` in their Node API).
Arguments are filled in schema order;
an array fills a variadic. An argument left out before one that is given takes
its `default`; without one, the input is an error
(`ARG is given, so EARLIER must be too`).

**Paths.** A caller may give a base directory: then relative values of path
options and arguments (`path`, `file:*`, `dir:*`) are resolved against it,
except `-`, URLs (`scheme://...`) and the `disabled`/`false` sentinels.
Without one, the tool resolves them against its working directory as usual
(section 6).

**Secrets** (section 1.5). A caller may pass secret options in the
environment, under their variable names, instead of on the command line where
other users can see them in `ps`; array options stay on the command line.
Then a value in the tool's config file takes precedence, as usual. Command
lines shown or logged replace a secret's value with `***`.

**Commands** (section 1.7). Each command without commands of its own is a
tool: its words follow the program's (`tasks db migrate`), its command line
starts with them, and its schema has the command's arguments, the options of
the command and of every command above it (nearest first), the nearest
declared effects, stdin and stdout, and every relationship and required
command on the way.

**Serving tools.** A server exposing tools to callers (an API, an MCP
server) can limit which: `allow` and `deny` patterns are globs over a tool's
words joined by `/` (`*` within a word, `**` across words; a tool must match
an `allow` pattern when there are any, and no `deny` pattern), from its own
options and from the root `.clyops` file (both apply); a read-only mode
serves only tools declaring the `read-only` effect. Path inputs can be
confined to directories: the value, resolved like above with symlinks
followed, must lie inside one of them, and values with a scheme are refused.

**Server-set inputs.** A caller who sets a path input chooses which file the
tool reads or writes, and one who sets a `file:executable` input chooses what
runs on the host. So a server that takes input over a network (an HTTP API,
MCP over HTTP) MUST NOT accept these from callers unless its operator opens
them, and a local one (MCP over stdio, a desktop runner) MAY:

| Rule | Closed unless |
| --- | --- |
| `file:executable` | the operator explicitly allows executable inputs |
| `path`, `file:exists`, `file:readable`, `file:writable`, `dir:exists`, `dir:writable` | path inputs are confined to directories (above); they are then open, and confined |

The `secret:` form of a rule is closed the same way. A closed option is left
out of the input's JSON Schema, and input that sets it is an error naming the
option; the tool gets its value from its environment, config file or default.
An argument has none of those, so a tool whose required argument is closed is
not served (the server says so when it starts), and an optional one is left
out like an option.

**JSON Schema.** The input's JSON Schema has one property per argument and
option (except `help`) under the key above. Types follow the validation rule:
`int` → `integer` with `minimum`/`maximum` from the bounds, `float` →
`number`, `port` → `integer` 1–65535, `bool` and flags → `boolean`, `choice` →
string `enum`, `string:` bounds → `minLength`/`maxLength`, `regex:` →
`pattern`, and `ip`, `hostname`, `url`, `email`, `uuid` and `date` → `pattern`
with the section 5 regex, `json` → any JSON value (no `type`) with
`contentMediaType: "application/json"`; everything else is a string. A
`json:SCHEMA` input is its `schema` (section 8) with
`contentMediaType: "application/json"` added and `$schema` and `$id` removed
(tools may share a schema). Inside it, a `$ref` starting with `#` is rewritten
to point into the input's schema (`#/$defs/x` under the `payload` key becomes
`#/properties/payload/$defs/x`, or `#/properties/payload/items/$defs/x` for an
array), and any other `$ref` (a URL) becomes `"$comment": "JSON Schema: URL"`,
so the input is documented but not checked. A server may first fetch the
documents such references name, with a timeout and a size limit, and place
each in the input schema's `$defs` keyed by its URL, rewriting the references
(and those inside the fetched document, resolved against its URL) to point
there; it never fetches while a probe runs, and a reference it doesn't fetch
stays a `$comment`. A schema the server's validator can't compile (a `#`
reference to nothing, an unknown `type`) leaves that input unchecked, as an
unfetched one is, with a warning, rather than failing the tool's calls. A
`null` schema is the same as `json`. A server validates a `json` input given
as a string by parsing it first: input that isn't valid JSON is an error, and
the parsed value must match the schema. Array options and
variadics are arrays of that. Descriptions and typed defaults are carried
over; secret options are marked `writeOnly: true` and `format: "password"`.
Required arguments are required; options are not, since a tool may get
a required option from its environment or a config file. Each pair of
`exclusive` options becomes an `allOf` entry `{"not": {"required": [A, B], …}}`
(a flag given as `false` or a `null` value doesn't count); the other
relationships are left to the tool, like required options.

**Listing values.** A server can offer the values of an input whose
schema entry is `"dynamic": true` (section 9.2). It takes the input's key, the
other inputs given so far, a prefix, a limit and an offset, turns the other
inputs into words as above (leaving out ones it can't place, such as an
argument after a missing one, and closed inputs), and runs
`prog --complete-values NAME PREFIX LIMIT OFFSET -- COMMAND-WORDS... WORDS...`
(section 9.3), answering `{"values": [...], "more": BOOL}`. Asking for an input
that isn't dynamic, or is closed, is an error naming it. A server caps the
limit (the reference servers default to 100 and allow at most 1000).

## 14. Roles on file descriptors

A program declares the streams it can write or read beyond stdin, stdout and
stderr as roles (1.3). The runner that starts it decides which roles it wants
and on which descriptors, and says so in `CLYOPS_FDS`.

**Well-known roles.** Four names mean the same to every runner:

* `meta`: one JSON document describing the main output (stdout), written
  before the first byte of it, e.g. a file name or content length;
* `progress`: newline-delimited JSON objects, one per update. Runners
  understand these optional fields and keep any others: `pct` (0 to 100),
  `done` and `total` (counts of work, e.g. bytes or files), `stage` (a short
  name for the current step) and `message` (text for a person);
* `log`: structured log lines, kept apart from the human-readable stderr;
* `result`: the machine-readable result, when stdout carries something else.

Any other name is free text for runners that know the program.

**`CLYOPS_FDS`** maps roles to descriptors: comma-separated `NAME:FD` entries,
whitespace around them ignored, e.g. `meta:3,progress:4`. The runner puts each
descriptor at its number before starting the program, e.g. with `dup2`, the
`stdio` array of Node's `spawn` or Go's `ExtraFiles`; the kernel keeps the
numbers across `exec`, and as the descriptors are already open the program's
runtime can't take those numbers for itself. `FD` is 2 or more, so a role can
share stderr (`CLYOPS_FDS=progress:2 mytool` shows progress on the terminal).
An entry that isn't `NAME:FD`, or maps to 0 or 1, is ignored with a warning
(`Ignoring CLYOPS_FDS entry 'E'`, section 11); a name given twice uses the last
entry. Names the program doesn't declare are ignored silently, so one mapping
can serve several programs.

Without `CLYOPS_FDS`, or for a role it doesn't name, the program writes and
reads no extra descriptors: it must work with only stdin, stdout and stderr.
After a successful parse, each role the selected command or its ancestors
declare that `CLYOPS_FDS` maps to a descriptor that isn't open is reported
once with a warning (`CLYOPS_FDS maps 'NAME' to FD, but descriptor FD isn't
open`, section 11): usually a launcher between the runner and the program
dropped it. This is best effort: a runtime that opens descriptors of its own
at startup (Node, the JVM, Go) can take a dropped number, which then looks
open, and the program's writes go there. A launcher must therefore `exec` the
program, or pass the mapped descriptors on, never close them. A
descriptor merely being open proves nothing, since language runtimes (Node's
event loop, the JVM, Go) open low-numbered descriptors of their own.

**Reading the mapping.** Libraries read `CLYOPS_FDS` once, when parsing starts
or at the first helper call before that, and keep the mapping for the life of
the CLI. They then remove the variable from the process environment when it
holds the value they read, so programs they start don't inherit descriptors by
accident (Java cannot change its environment; a Java program removes it from
`ProcessBuilder.environment()`). A runner also closes every descriptor above 2
it doesn't map before starting the program.

**Scope.** Declarations belong to the level they are registered on and show
in that level's help and schema. At run time the selected command (1.7) and
its ancestors are searched, nearest first.

**Helpers.** Every package ships three, called after parsing:

* `fdOpen(NAME)`: the descriptor for a declared role when `CLYOPS_FDS` maps it
  and it is open, otherwise none (`-1`, `null` or the language's equivalent).
  A program uses it to read an `in` role or write raw bytes.
* `emit(NAME, VALUE)`: write `VALUE` to an `out` role, followed by a newline
  unless it already ends with one. A string is written as is; in languages
  with native JSON values, any other value is written as compact JSON. Each
  call is one `write` where the platform allows, so lines of up to 4 KiB from
  several processes sharing a pipe don't interleave. It does nothing when
  `fdOpen` finds none and ignores write errors (the reader went away). An
  undeclared `NAME`, or one declared `in`, is a programming error (`Unknown
  role 'NAME'`, `Role 'NAME' is not an output`).
* `forwardFds(NAME...)`: the `CLYOPS_FDS` value that passes the named roles on
  to a program this one starts, `NAME:FD` for each that is mapped and open
  (declared here or not), e.g. `progress:4`; empty when there are none. The
  program sets it in the child's environment and keeps the descriptors open in
  the child (Node and Python's `subprocess` close or mark them close-on-exec
  unless told otherwise). Streams of lines, `progress` and `log`, can be
  shared this way; `meta` and `result` describe one program's output and
  should not be.

Descriptors are a POSIX notion: where there are none (Windows), `fdOpen`
returns none, `emit` does nothing and `forwardFds` is empty.

## 15. Documentation (`clyops-doc`)

`clyops-doc` writes documentation from a program's `--help-json-schema`
(section 8) alone, so every language and compiled tools get the same pages
without the program running anything else. It is itself a clyops program, so
`clyops-doc --help-json-schema | clyops-doc` is its own man page.

**Input.** The schema on stdin, or from `--schema FILE`. Input that isn't a
schema (`"clyops": 1` with `options` and `arguments`) is an error, exit 1. With
`--root DIR` it reads no schema: it finds tools under `DIR` (a directory or a
dispatcher definition) by the dispatcher's rules (section 12) and asks each for
`--help-json-schema`; an executable that isn't detected as a clyops tool, or
whose probe fails, is skipped with a warning, and none at all is an error.

**Options.** Each can also be set as `CLYOPS_DOC_<OPTION>`.

| Option | Meaning |
| --- | --- |
| `--format` | `man` (default), `markdown` or `html` |
| `--name` | How the program is run (default: `script`), e.g. `mytool media to-pcm`; with `--root`, the dispatcher's name (default: the directory's) |
| `--section` | Manual section, default `1` |
| `--version`, `--date` | Header fields; the date defaults to today, or to `SOURCE_DATE_EPOCH`'s |
| `--out-dir DIR` | Write page files into `DIR` instead of one page to stdout |
| `--prefix PREFIX` | Like `--out-dir PREFIX/share/man/man<section>`, man pages only; warns when `manpath` (or `MANPATH`) doesn't include `PREFIX/share/man` |
| `--split` | A page per runnable command |
| `--execute` | Write the files; without it, only list them |

`--schema` and `--root` are exclusive, as are `--out-dir` and `--prefix`.
`--root`, `--split` and `--execute` need `--out-dir` or `--prefix`. Writing
prints each file's path on stdout, whether or not it was written, and leaves a
file that already has the page's content untouched. Because it can write files,
`clyops-doc` declares `idempotent` and `destructive`.

**Sections**, in this order, each only when it has content:

| Section | From the schema |
| --- | --- |
| NAME | the page name and the first sentence of `description` |
| SYNOPSIS | a usage line per runnable command, as help writes it (section 7) |
| DESCRIPTION | `description`, a paragraph per blank-line-separated block |
| ARGUMENTS, OPTIONS, STREAMS, NOTES | for a program without commands: its arguments, its options except `help` (each with required, repeatable, secret, default, accepted values and `env` when it has one, and a `json:SCHEMA` input's schema as indented JSON, unless it only references a URL), `stdin`, `stdout` and roles, then effects, relationships and required commands |
| COMMANDS | for a program with commands: each runnable command with the same parts |
| ENVIRONMENT | the precedence rule, each option's `env` once (options whose `env` is `null` are left out), `CLYOPS_FDS` when there are roles, `CLYOPS_SILENT`, `CLYOPS_MAX_WIDTH`, `NO_COLOR` |
| FILES | when `config` is set: the option and variable naming the file, its default, the line format and prefixes (section 4) |
| EXIT STATUS | 0, 1, and the program's own |
| EXAMPLES | `epilog`, as is |
| SEE ALSO | with `--split` or `--root`, the other pages |

A runnable command has its own options and then its ancestors', nearest first;
the nearest non-empty `effects`, `stdin` and `stdout`; each role name's nearest
declaration; and every relationship and required command from the program
down (as section 13 expands commands). A level that declares no effects is
documented as "not declared, so treat it as possibly destructive".

**Pages.** A page's name is its invocation with spaces turned into hyphens
(`mytool media to-pcm` is `mytool-media-to-pcm`), used in the man header, the
NAME line and the file name: `NAME.SECTION` for man, `NAME.md`, `NAME.html`.
With `--split`, the program's page has its own options and a list of the
commands, and each runnable command gets a page as if it were a program. With
`--root`, each tool gets a page (or, with `--split`, its pages) and the
dispatcher's name gets an index page. Two pages with one name are an error.

**Formats.** Man pages use only `man(7)` macros (`.TH .SH .SS .PP .TP .nf .fi
.RS .RE .BR`), so groff and mandoc both render them. Text has `\` written as
`\e` and `-` as `\-`, and a line starting with `.` or `'` gets `\&` in front.
Markdown is CommonMark whose first line is the comment `<!-- Generated by
clyops-doc from --help-json-schema. Do not edit; regenerate instead. -->`, with
markup characters escaped. HTML is one standalone page with every value
escaped. A program declares one `stdout` type, so `clyops-doc`'s is
`text/plain`; what it writes is `text/troff`, `text/markdown` or `text/html`
by `--format`.

## 16. Batch runs (`clyops-each`)

`clyops-each` runs a command once for each record of a data file, filling the
command line and environment from the record. It is the standalone program
`clyops-each`, and every dispatcher (section 12) offers the same behavior as
the global option `--each`:

```
clyops-each [OPTIONS] FILE -- COMMAND...
prog --each [OPTIONS] FILE -- WORDS...
```

With a dispatcher, `WORDS` are the words after the dispatcher's name
(`mytool --each list.csv -- media to-pcm '{{row.url}}'`), resolved to a tool
through the tree as running does; words that reach no command are an error for
that record. `--each` is an option rather than a command, so it never shadows
a tool named `each`.

**Records.** `FILE` (`-` for stdin) is read whole before anything runs. Its
format is `--format` or, by default, its extension: `csv`, `tsv`, `json` or
`jsonl` (also `.ndjson`); stdin needs `--format`.

* `csv`: RFC 4180. The first line names the fields; a leading UTF-8 BOM is
  dropped; quoted fields may hold commas, quotes (`""`) and newlines; a line
  ending is `\n` or `\r\n`; blank lines are skipped. A header naming a field
  twice, text after a closing quote and a record with more or fewer fields
  than the header are errors, all reported, with their line numbers. Every
  value is a string.
* `tsv`: the same with tabs and no quoting.
* `json`: an array of objects.
* `jsonl`: one object per non-blank line.

Records are numbered from 1 in file order. A record that isn't an object is
an error.

**Templates.** `{{ EXPR }}` in a command word, `--map` value or `--env` value
is replaced by a value, with spaces around `EXPR` ignored:

* `row.FIELD`: the record's field. `FIELD` is first looked up whole (so CSV
  headers may contain spaces or dots), then as a dot path into nested JSON
  objects (`row.creative.id`).
* `each.row`: the record number; `each.file`: `FILE` as given.

Strings are used as given, numbers and booleans in their JSON spelling, `null`
as the empty string, objects and arrays as JSON text. Any other expression is
an error before anything runs, as is a `row.FIELD` whose first part no record
has. A word or value that is exactly one template, whose field is missing,
`null` or empty in a record, is **unset** for that record: the command word is
left out, the `--map` key isn't passed and the `--env` variable isn't set. A
missing field inside a longer value (`build/{{row.id}}`) is an error for that
record. Filling a word never splits it: each command word stays one argument,
and nothing is read by a shell.

**Mapping.** Besides the filled-in command words, values reach the tool through
its schema (section 8), as section 13 turns JSON input into a command line:

* `--map KEY=TEMPLATE` (repeatable) sets input `KEY` (matched to an option or
  argument by the section 13 keys) to the filled-in template. A value that is
  exactly one template passes the field's JSON value as is, so an array fills
  an array option or variadic and `true` sets a flag; otherwise the value is a
  string. Text without `{{` is a literal.
* `--auto` also maps every field whose name is a section 13 key of the tool;
  fields matching nothing are left alone. `--skip FIELD` (repeatable) keeps a
  field out of `--auto`. A `--map` for the same input wins.
* `--env NAME=TEMPLATE` (repeatable) sets an environment variable for the
  tool.

Nothing is mapped unless asked: without `--map` or `--auto` the tool's schema
is not read. With them, the program is asked once for its schema
(`PROGRAM --help-json-schema`, with no other arguments, whatever the record).
A program that is a dispatcher (section 12) is asked with its leading command
words instead (those before the first word starting with `-`), one more word at
a time, until one answers; a dispatcher running `--each` only probes programs
it detects as clyops tools. When the schema has commands (1.7), the tool is the
command the remaining words reach, following the command tree from its top
down to a command without commands, expanded as in section 13: options the
schema declares (with their values) may come before a command word, and a word
that names no command is an error. A `--map` key that matches no input is an
error. The mapped
input is placed after the command words: positionals first (with `--` before
them when one starts with `-`), then options in schema order. Secret options
(1.5) are passed in the environment under their variable names, and command
lines shown or reported have their values replaced by `***`.

**Checking first.** Every record is filled in and mapped before any record
runs. Errors (a template, a field count, a flag value that isn't a boolean
word, a value failing its option's or argument's validation rule (section 5,
`json:SCHEMA` included),
an argument given after a missing one) are reported for every record, at most
20 lines followed by `… and N more`, and nothing runs; exit 1. Path rules
(`path`, `file:*`, `dir:*`) are not checked here, since an earlier record may
create the file. `--dry-run` stops after the check and prints each record's
command line, one per line, prefixed `#N ` and quoted for POSIX shells, with
`--env` variables as `NAME=VALUE` words in front.

**Running.** `-P, --parallel N` (default 1) records run at once, in record
order. Each runs in the caller's directory with stdin closed (`/dev/null`) and
the caller's environment, minus `CLYOPS_FDS`, plus its `--env` and secret
variables. With `--logs DIR` its stdout and stderr go to `DIR/N.out` and
`DIR/N.err`; otherwise, with `-P 1`, they are the caller's, and with more, each
record's output is captured and written to the caller's stdout and stderr
when the record ends, so records' output never interleaves. A tool whose
schema declares an `out` role `result` (section 14) gets it on descriptor 3
(`CLYOPS_FDS=result:3`, Unix only), and what it writes goes in the report.
Since the schema is only read with `--map` or `--auto`, the result is only
captured with one of them.

A record **fails** when its tool can't start or exits non-zero. By default the
others still run; with `--fail-fast` no record starts after one fails. While
running, a line per finished record goes to stderr (`info`/`error`, section
11): `#N ok (1.2s)` or `#N failed: exit 3 (0.4s)`, then a summary line:
`12 records: 10 ok, 2 failed, 0 skipped`, where skipped records are those
`--resume` skipped and those `--fail-fast` never started. The exit status is 0
when none failed, otherwise 1.

**Report.** `--report FILE` writes one JSON object per finished record, in
the order they finish:

```json
{"row": 3, "status": "ok", "exit": 0, "signal": null, "durationMs": 812,
 "command": ["mytool", "render", "--input", "a.wav"], "env": {"REGION": "eu"},
 "key": "9f3c2a1b4d5e6f70", "result": {"frames": 120},
 "stdout": "logs/3.out", "stderr": "logs/3.err", "error": null}
```

`status` is `ok` or `failed`; `exit` is the exit code, `null` when killed by
signal `signal` or not started (then `error` says why); `command` and `env` are
redacted as above, with secret variables left out of `env`; `result` is the
`result` role's output parsed as JSON, or as text when it isn't JSON, and is
left out when there was none; `stdout` and `stderr` are only there with
`--logs`. `key` is the 64-bit FNV-1a hash, as 16 lowercase hex digits, of the
redacted command words and then the `env` entries as `NAME=VALUE`, sorted by
name, each followed by a NUL byte: it identifies what ran, not where the record
was in the file.

**Resume.** `--resume` (which needs `--report`) reads the existing report and
skips every record whose `key` has a line with status `ok`, appending new
lines to the report instead of replacing it. Records edited, added or moved
since are matched by what they run, so only the changed or failed ones run
again.

## 17. Config files tool (`clyops-config`)

`clyops-config` reads and edits config files (section 4) without running the
programs that read them: one Rust binary, so scripts on hosts without Node can
use it. The Bash library wraps it (`clyops_config_*`). Its commands:

```
clyops-config resolve FILE [PREFIX...] [--schema FILE | --tool PROGRAM] [--json]
clyops-config check   FILE PREFIX... (--schema FILE | --tool PROGRAM) [--strict PREFIX]... [--json]
clyops-config set     FILE KEY=VALUE [--in TOP]
clyops-config unset   FILE KEY [--in TOP]
clyops-config argv    FILE PREFIX... (--schema FILE | --tool PROGRAM) [--env]
```

`--schema FILE` reads a `--help-json-schema` document (`-` for stdin);
`--tool PROGRAM` runs `PROGRAM --help-json-schema`. Only the schema's top level
is used: its `options`, and `config` when it has one. A validation rule the
library doesn't know is treated as no rule. Errors go to stderr; the exit
status is 0 on success and 1 for any error: a usage error, a file that can't be
read, a failed check or a value refused.

**Reading.** Files are read as section 4 reads them: includes in place,
`@include?` skipped when nothing is at its path, the same errors. A line's
*prefix* and *key* depend on the mode:

* **Program mode** (one or more `PREFIX`es): a line belongs to the first
  `PREFIX` it starts with and is skipped otherwise, exactly as a program
  declared with those prefixes reads it. Keys are not kept apart by prefix, so
  `matcher:x` then `matcher-serve:x` is one key `x`, set by the later line.
* **Grouped mode** (no `PREFIX`): every `KEY=VALUE` line is read, its prefix
  being the text up to and including the first `:` before the `=`, or `""`
  when there is none. Each prefix is resolved on its own.

The key is the trimmed text between the prefix and the first `=`, without a
leading `--`; the value is the trimmed rest. The last line for a key wins.

**resolve** prints the effective values. Text output is one `KEY=VALUE` line
per key, sorted by key; in grouped mode the key is written with its prefix
(`matcher:x=1`), sorted by prefix and then key. Values can't hold a newline, so each line is one value. With
`--json`:

```json
{"values": {"x": {"value": "1", "prefix": "matcher:", "file": "/etc/a.cfg", "line": 3}},
 "include": {"file": "/etc/top.cfg", "includes": [
   {"file": "/etc/a.cfg", "line": 1, "optional": false, "missing": false, "includes": []}]}}
```

In grouped mode `values` is keyed by prefix first: `{"matcher:": {"x": {...}}}`.
`file` is an absolute path and `line` counts from 1. `include` is the include
tree in reading order: each `@include` or `@include?` line, with its absolute
target, and `missing: true` for an `@include?` that was skipped. Given a schema,
the value of each key naming a secret option (1.5) is written `***`, in text
and JSON.

**check** reads in program mode and reports, in file order:

* `unknown`: a key that isn't an option of the schema, under a strict prefix
  (the schema's `config.strict` and every `--strict PREFIX`);
* `ignored`: the same under any other prefix, which the program ignores;
* `invalid`: a value its option's validation rule (section 5), or a flag's
  boolean words, refuses. Every line is checked, not only the winning one.
  Relative paths are resolved against the defining file's directory first;
* `overridden`: a line a later line for the same key replaces (in program mode,
  under any of the prefixes), naming the line that replaces it.

Text output is one line per finding, `FILE:LINE: KIND: MESSAGE`, for example
`/etc/a.cfg:4: unknown: store-linear-reaper-intervall-ms is not an option (prefix matcher-serve: is strict)`.
With `--json` it is an array of `{"kind", "error", "prefix", "key", "file",
"line", "message"}`, `error` being true for `unknown` and `invalid`. The exit
status is 1 when any finding is an error.

**set** makes `FILE` hold `KEY=VALUE`, written exactly as given (`set
/etc/a.cfg matcher-serve:store-shards=4`). `KEY` is a prefix and a key, or a
bare key for a file read without prefixes; `--key` and `key` are the same key.
Only `FILE` changes, and only one line: the last line in `FILE` with the same
prefix and key is replaced, or, when there is none, the line is appended.
Comments, blank lines, order and `@include` lines stay as they were. `FILE` is
created when it doesn't exist (not its directory). A value holding a newline
or a carriage return, or starting or ending with whitespace, is refused, since
section 4 couldn't read it back; so is a key holding `=`.

**unset** removes every line in `FILE` with the same prefix and key, and
nothing else; removing nothing is not an error.

Both write atomically: a temporary file in the same directory, renamed over
`FILE`, keeping its mode and, where permitted, its owner and group (an error
otherwise). A `FILE` that is a symlink is edited at its target. With `--in
TOP`, the stack `FILE` belongs to is resolved from `TOP` (grouped mode) after
the write, and a warning names the line that still wins for that prefix and
key when it isn't the one `set` wrote, or the line that still sets it after
`unset` (`warning: matcher:x is overridden by /run/top.cfg:12`). Without
`--in`, `TOP` is `FILE` itself.

**argv** turns a prefix list into a command line for a program that reads its
own options from its command line rather than from these config files. The
keys resolved in program mode become JSON input (section 13), each value a
string, a list of one for an array option, and the input goes through
`toArgv` with the schema. Keys naming the schema's config option, or an
option whose `role` is `config-file` or `config-json`, are left out. A key that
is no option is an error, and so is a value `toArgv` refuses. The words are
written NUL-terminated (each followed by a NUL byte), without the program's
name. Secret options never appear in the words: when there are any, a note on
stderr says to run `argv --env`, which instead writes `NAME=VALUE` entries,
NUL-terminated, for the secret options, `NAME` being the option's `env` (8). A
secret option whose `env` is null or empty is an error.
