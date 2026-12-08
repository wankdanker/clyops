# clyops-each

Run a command once for each record of a CSV, TSV, JSON or JSONL file. Fields fill in the command's
words, environment variables and, through the tool's `--help-json-schema`, its options and
arguments. Every record is checked before any of them runs, and records can run in parallel, write a
per-record report and resume where a run left off.

```sh
clyops-each creatives.csv -P 4 --report run.jsonl \
  --map url='{{row.url}}' --map output_dir='build/{{row.creative_id}}' \
  -- mytool render
```

Any dispatcher built with [clyops-dispatch](../dispatch) offers the same as the global option
`--each`, with the command words relative to the dispatcher:

```sh
mytool --each creatives.csv --map url='{{row.url}}' -- render
```

`--each` is an option rather than a command, so it never hides a tool named `each`. The
[spec](../../spec/SPEC.md#16-batch-runs-clyops-each) is the full contract.

## Install

`clyops-each` ships in the same release archive as `clyops-dispatch`
([latest release](https://github.com/wankdanker/clyops/releases/latest)); put both on your `PATH`.
Or build it with `cargo install clyops-each`.

## Records

The format comes from the file's extension (`.csv`, `.tsv`, `.json`, `.jsonl` or `.ndjson`) or
`--format`. `-` reads stdin, and then `--format` is needed.

- **CSV**: the first line names the fields. Quoted fields can hold commas, `""` and line breaks.
- **TSV**: the same with tabs and no quoting.
- **JSON**: an array of objects. **JSONL**: one object per line.

Records are numbered from 1.

## Templates

Command words, `--map` values and `--env` values can hold templates:

| Template | Value |
| --- | --- |
| `{{row.FIELD}}` | the record's field; `FIELD` may contain spaces, or be a dot path into nested JSON (`row.creative.id`) |
| `{{each.row}}` | the record number |
| `{{each.file}}` | the file as given |

Quote templates for your shell (`'{{row.url}}'`). A filled-in word is always exactly one argument,
whatever it contains: nothing goes through a shell.

A word or value that is **exactly one template** is left out for a record whose field is missing,
`null` or empty. That makes optional columns easy:

```sh
# 'sub' is empty for some records: those run 'mytool FILE' instead of 'mytool SUB FILE'.
clyops-each jobs.csv -- mytool '{{row.sub}}' '{{row.file}}'
```

A missing field inside a longer value (`build/{{row.id}}`) is an error for that record. A field
that no record has at all is an error before anything runs, so a typo fails early.

## Mapping fields to a tool's options

Writing options into the command words (`--out 'build/{{row.id}}'`) works for any program. For a
clyops tool, `--map` and `--auto` go through its schema instead, the way
[clyops-api and clyops-mcp](../../spec/SPEC.md#13-json-input-toargv) turn JSON into a command line:

- `--map KEY=TEMPLATE` sets the option or argument `KEY` (`out_dir`, `out-dir` and the lower-case
  variable name all match). A value that is exactly one template passes the field's JSON value as
  it is, so a JSON array fills a repeatable option or variadic argument, and `true`, `yes` or `1`
  sets a flag (`false`, `no` or `0` gives `--no-flag`). Text without `{{` is a literal.
- `--auto` also passes every field whose name matches one of the tool's options or arguments.
  Fields that match nothing are left alone. `--skip FIELD` keeps a field out of `--auto`, and
  `--map` wins over `--auto` for the same input.
- `--env NAME=TEMPLATE` sets an environment variable for the tool.

Nothing is mapped unless you ask for it. Without `--map` or `--auto`, the tool is never asked for
its schema. With them, it's asked once (a dispatcher is asked with its command words), and the
command words that follow pick the command in the schema, skipping any options the tool declares.

Through the schema, an empty value leaves the option out so the tool's default applies, values are
checked against the option's validation rule before anything runs, positional arguments go in
order (after `--` when one starts with `-`), and secret options are passed in the environment and
shown as `***`.

## Checking and running

Every record is filled in and mapped first. If any record has a problem, every problem is listed
(`#3: --port must be <= 65535, got 99999`) and nothing runs. Path rules aren't checked ahead,
since an earlier record may create the file.

| Option | |
| --- | --- |
| `-n, --dry-run` | Check every record and print its command line, without running it |
| `-P, --parallel N` | Records to run at once (default 1) |
| `--fail-fast` | Start no record after one fails (by default, the others still run) |
| `--logs DIR` | Each record's stdout and stderr in `DIR/N.out` and `DIR/N.err` |
| `-r, --report FILE` | A JSON line per finished record |
| `--resume` | Skip records the report says succeeded, and append to it |

With `-P 1`, output goes straight to the terminal. With more, each record's output is held and
written out when that record ends, so records never interleave. A line per record (`#3 ok
(1.2s)`, `#4 failed: exit 2 (0.3s)`) and a summary go to stderr. The exit status is 1 when any
record failed.

## Report and resume

```json
{"row":3,"status":"ok","exit":0,"signal":null,"durationMs":812,"command":["mytool","render","--input","a.wav"],"env":{"REGION":"eu"},"key":"9f3c2a1b4d5e6f70","result":{"frames":120},"error":null}
```

A tool that declares a `result` role (spec section 14) gets it on descriptor 3, and what it writes
lands in `result`. The schema is only read with `--map` or `--auto`, so `result` is only captured
with one of them. `key` identifies what ran (the command and environment), not where the record
sat in the file. So `--resume` still works after the file is edited: records that already succeeded
are skipped, and changed, new and failed ones run again.

## Possible later additions

- **XLSX input.**
- **Batches**: passing several records to a tool in one call, through a variadic argument or a
  repeatable option.
