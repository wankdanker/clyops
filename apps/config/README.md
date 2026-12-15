# clyops-config

Read, check and edit clyops config files (`prefix:key=value` lines and `@include`) without running
the programs that read them. One Rust binary, so scripts on hosts without Node or a language runtime
can use it; the Bash library wraps it as `clyops_config_*`.

```sh
clyops-config resolve run.cfg matcher: matcher-serve: --json
clyops-config check run.cfg matcher: matcher-serve: --tool matcher.sh
clyops-config set etc/a.cfg matcher-serve:store-shards=4 --in run.cfg
clyops-config unset etc/a.cfg matcher-serve:store-shards
clyops-config argv run.cfg mq-archive: --tool mq_archive
```

The [spec](../../spec/SPEC.md#17-config-files-tool-clyops-config) is the full contract.

## Install

`clyops-config` ships in the same release archive as `clyops-dispatch`
([latest release](https://github.com/wankdanker/clyops/releases/latest)). Or build it with
`cargo install clyops-config`.

## Reading

Files are read the way a clyops program reads them (spec section 4): `@include` in place,
`@include?` skipped when nothing is at its path, the last line for a key wins.

- **Program mode**, with one or more prefixes: a line belongs to the first prefix it starts with,
  exactly as a program declared with those prefixes reads it.
- **Grouped mode**, with no prefix: every `KEY=VALUE` line is read and each prefix (the text up to
  the first `:` before the `=`) is resolved on its own.

## Commands

**resolve** `FILE [PREFIX...]` prints the effective values as `KEY=VALUE`, sorted. `--json` adds
where each value came from (prefix, absolute file, line) and the include tree. Given a schema
(`--schema FILE` or `--tool PROGRAM`), secret options are written `***`.

**check** `FILE PREFIX... --schema|--tool` reports, as `FILE:LINE: KIND: MESSAGE` or a JSON array
with `--json`:

| Kind | Meaning | Fails the check |
| --- | --- | --- |
| `unknown` | not an option, under a strict prefix (the schema's `config.strict` or `--strict`) | yes |
| `ignored` | not an option, under any other prefix | no |
| `invalid` | refused by the option's validation rule | yes |
| `overridden` | replaced by a later line, which it names | no |

**set** `FILE PREFIX:KEY=VALUE` replaces the last line for that prefix and key in `FILE`, or appends
one; nothing else in the file changes. **unset** `FILE PREFIX:KEY` removes every line for it. Both
write atomically and keep the file's mode and owner. With `--in TOP` they warn when another line of
the stack `TOP` reads still wins.

**argv** `FILE PREFIX... --schema|--tool` writes the command line a program would get from its
config, as NUL-terminated words. Secret options are left out of the words; `--env` writes them
instead, as NUL-terminated `NAME=VALUE` entries for the options' `env` variables:

```sh
mapfile -d '' words < <(clyops-config argv run.cfg mq-archive: --tool mq_archive)
mapfile -d '' env < <(clyops-config argv run.cfg mq-archive: --tool mq_archive --env)
env "${env[@]}" mq_archive "${words[@]}"
```

Every command exits 0 on success and 1 on any error.
