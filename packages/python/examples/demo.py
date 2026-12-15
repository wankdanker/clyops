#!/usr/bin/env python3
"""The conformance demo CLI (spec/conformance/README.md) in Python."""
import json
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src"))
from clyops import Cli  # noqa: E402


def demo_hosts(words):
    """Completers (spec section 9.2): the DEMO_HOSTS entries, then words-N. They fail when DEMO_HOSTS is unset."""
    sys.stderr.write("completer ran\n")
    if "DEMO_HOSTS" not in os.environ:
        raise RuntimeError("DEMO_HOSTS is unset")
    return os.environ["DEMO_HOSTS"].split(";") + ([f"words-{len(words)}"] if words else [])


def hosts(request):
    """Library-paged: the library keeps the values starting with the prefix and pages them."""
    return demo_hosts(request.words)


def paged_hosts(request):
    """Paged: applies the request's prefix, offset and limit itself."""
    matching = [h for h in demo_hosts(request.words) if h.startswith(request.prefix)][request.offset:]
    return matching[:request.limit] if request.limit > 0 else matching


cli = Cli(name="demo", root=os.environ.get("DEMO_ROOT"))
cli.set_description("Demo program for the clyops conformance suite. It registers one of every kind of option and argument so that each implementation can be checked against the same help text, schema and resolved values.")
cli.set_epilog("Examples:\n  demo in.txt slow a b --tag x --tag y\n  demo in.txt -vc demo.conf")
cli.require_command("sh", "POSIX shell", "install dash")
cli.set_effects("idempotent", "network")
cli.set_stdin("Lines to process", "text/plain")
cli.set_stdout("The resolved values", "application/json")
cli.role("meta", "out", "Run metadata, before the values", "application/json")
cli.role("progress", "out", "Progress, one JSON object per line", "application/x-ndjson",
         '{"type":"object","properties":{"pct":{"type":"number"}}}')
cli.role("extra", "in", "Extra lines to process", "text/plain")

cli.arg("input", "Input file", "", "path")
cli.arg("mode", "Processing mode", "fast", "choice:fast,slow")
cli.arg_variadic("rest", "Extra items")

cli.opt("CONFIG",   "config",   "c", "optional",  "Config file to load",   "Config",     "path")
cli.opt("VERBOSE",  "verbose",  "v", "flag",      "Enable verbose output", "Output")
cli.opt("QUIET",    "quiet",    "q", "flag",      "Suppress output",       "Output")
cli.opt("COLOR",    "color",    "",  "auto",      "When to use color",     "Output",     "choice:auto,always,never")
cli.opt("OUT",      "out",      "o", "out.txt",   "Output path",           "Output",     "path")
cli.opt("NOTES",    "notes",    "",  "optional",  "Free-form notes. This description is deliberately long so that the help output has to wrap it onto several lines at the default width of one hundred columns.", "Output")
cli.opt("COUNT",    "count",    "n", "3",         "Number of iterations",  "Options",    "int:1-10")
cli.opt("RATIO",    "ratio",    "",  "0.5",       "Mix ratio",             "Options",    "float:0-1")
cli.opt("ENABLED",  "enabled",  "",  "true",      "Enable processing",     "Options",    "bool")
cli.opt_array("TAG", "tag",     "t",              "Tag to attach",         "Options",    "string:1-8")
cli.opt("NO_CACHE", "no-cache", "",  "flag",      "Disable the cache",     "Options")
cli.opt("KEY",      "key",      "k", "",          "API key",               "Auth",       "secret")
cli.opt("HOST",     "host",     "H", "localhost", "Server host",           "Network",    "hostname")
cli.opt("PORT",     "port",     "p", "8080",      "Server port",           "Network",    "port")
cli.opt("ENDPOINT", "endpoint", "",  "optional",  "Endpoint URL",          "Network",    "url")
cli.opt("ADDR",     "addr",     "",  "optional",  "Bind address",          "Network",    "ip")
cli.opt("ID",       "id",       "",  "optional",  "Request identifier",    "Validation", "uuid")
cli.opt("EMAIL",    "email",    "",  "optional",  "Contact email",         "Validation", "email")
cli.opt("DATE",     "date",     "",  "optional",  "Start date",            "Validation", "date:YYYY-MM-DD")
cli.opt("CODE",     "code",     "",  "optional",  "Three-letter code",     "Validation", "regex:^[A-Z]{3}$")
cli.opt("LEVEL",    "level",    "",  "optional",  "Level",                 "Validation", "int")
cli.opt("SIZE",     "size",     "",  "optional",  "Size code",             "Validation", "string:4")
cli.opt("PAYLOAD",  "payload",  "",  "optional",  "JSON payload",          "Validation", "json")
cli.opt("FILTER",   "filter",   "",  "optional",  "JSON filter",           "Validation", "json:{\"type\":\"object\"}")
cli.opt("SHAPE",    "shape",    "",  "optional",  "JSON shape",            "Validation", "json:shape.json")
cli.opt("EVENT",    "event",    "",  "optional",  "JSON event",            "Validation", "json:https://example.com/event.json")
cli.opt("DATA_DIR", "data-dir", "d", "optional",  "Data directory",        "Files",      "dir:exists")
cli.opt("SRC",      "src",      "",  "optional",  "Source file",           "Files",      "file:exists")
cli.opt("DEST",     "dest",     "",  "optional",  "Destination file",      "Files",      "file:writable")
cli.opt("EXEC",     "exec",     "",  "optional",  "Program to run",        "Files",      "file:executable")
cli.opt_array("INCLUDE", "include", "I",          "Include directory",     "Files",      "path")

cli.set_config("config", "demo:,shared:,own:")
cli.set_config_strict("own:")
cli.set_path_search("config", "conf")
cli.set_option_env("level", "DEMO_LEVEL")
cli.set_option_env("quiet", "DEMO_QUIET")
cli.set_option_env("notes", "")
cli.complete("host", hosts)
cli.complete("rest", paged_hosts, paged=True)
cli.exclusive("endpoint", "addr")
cli.requires("dest", "src")

cli.run()
cli.emit("meta", '{"extra":true}' if cli.fd_open("extra") is not None else '{"extra":false}')
cli.emit("progress", '{"pct":100}')

longs = ["config", "verbose", "quiet", "color", "out", "notes", "count", "ratio", "enabled", "tag", "no-cache", "key",
         "host", "port", "endpoint", "addr", "id", "email", "date", "code", "level", "size", "payload", "filter", "shape", "event", "data-dir", "src", "dest",
         "exec", "include", "help"]
print(json.dumps({"values": json.loads(cli.values_json()), "sources": {k: cli.source(k) for k in longs}}, indent=2))
