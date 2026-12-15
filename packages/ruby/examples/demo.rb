#!/usr/bin/env ruby
# frozen_string_literal: true

# The conformance demo CLI (spec/conformance/README.md) in Ruby.
require_relative "../lib/clyops"

# Completers (spec section 9.2): the DEMO_HOSTS entries, then words-N. They fail when DEMO_HOSTS is unset.
demo_hosts = lambda do |words|
  $stderr.write("completer ran\n")
  ENV.fetch("DEMO_HOSTS").split(";", -1) + (words.empty? ? [] : ["words-#{words.length}"])
end
# Library-paged: the library keeps the values starting with the prefix and pages them.
hosts = ->(request) { demo_hosts.(request.words) }
# Paged: applies the request's prefix, offset and limit itself.
paged_hosts = lambda do |request|
  matching = demo_hosts.(request.words).select { |h| h.start_with?(request.prefix) }.drop(request.offset)
  request.limit.positive? ? matching.take(request.limit) : matching
end

cli = Clyops::Cli.new(name: "demo", root: ENV["DEMO_ROOT"])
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

cli.arg "input", "Input file", "", "path"
cli.arg "mode", "Processing mode", "fast", "choice:fast,slow"
cli.arg_variadic "rest", "Extra items"

cli.opt "CONFIG",   "config",   "c", "optional",  "Config file to load",   "Config",     "path"
cli.opt "VERBOSE",  "verbose",  "v", "flag",      "Enable verbose output", "Output"
cli.opt "QUIET",    "quiet",    "q", "flag",      "Suppress output",       "Output"
cli.opt "COLOR",    "color",    "",  "auto",      "When to use color",     "Output",     "choice:auto,always,never"
cli.opt "OUT",      "out",      "o", "out.txt",   "Output path",           "Output",     "path"
cli.opt "NOTES",    "notes",    "",  "optional",  "Free-form notes. This description is deliberately long so that the help output has to wrap it onto several lines at the default width of one hundred columns.", "Output"
cli.opt "COUNT",    "count",    "n", "3",         "Number of iterations",  "Options",    "int:1-10"
cli.opt "RATIO",    "ratio",    "",  "0.5",       "Mix ratio",             "Options",    "float:0-1"
cli.opt "ENABLED",  "enabled",  "",  "true",      "Enable processing",     "Options",    "bool"
cli.opt_array "TAG", "tag",     "t",              "Tag to attach",         "Options",    "string:1-8"
cli.opt "NO_CACHE", "no-cache", "",  "flag",      "Disable the cache",     "Options"
cli.opt "KEY",      "key",      "k", "",          "API key",               "Auth",       "secret"
cli.opt "HOST",     "host",     "H", "localhost", "Server host",           "Network",    "hostname"
cli.opt "PORT",     "port",     "p", "8080",      "Server port",           "Network",    "port"
cli.opt "ENDPOINT", "endpoint", "",  "optional",  "Endpoint URL",          "Network",    "url"
cli.opt "ADDR",     "addr",     "",  "optional",  "Bind address",          "Network",    "ip"
cli.opt "ID",       "id",       "",  "optional",  "Request identifier",    "Validation", "uuid"
cli.opt "EMAIL",    "email",    "",  "optional",  "Contact email",         "Validation", "email"
cli.opt "DATE",     "date",     "",  "optional",  "Start date",            "Validation", "date:YYYY-MM-DD"
cli.opt "CODE",     "code",     "",  "optional",  "Three-letter code",     "Validation", "regex:^[A-Z]{3}$"
cli.opt "LEVEL",    "level",    "",  "optional",  "Level",                 "Validation", "int"
cli.opt "SIZE",     "size",     "",  "optional",  "Size code",             "Validation", "string:4"
cli.opt "PAYLOAD",  "payload",  "",  "optional",  "JSON payload",          "Validation", "json"
cli.opt "FILTER",   "filter",   "",  "optional",  "JSON filter",           "Validation", "json:{\"type\":\"object\"}"
cli.opt "SHAPE",    "shape",    "",  "optional",  "JSON shape",            "Validation", "json:shape.json"
cli.opt "EVENT",    "event",    "",  "optional",  "JSON event",            "Validation", "json:https://example.com/event.json"
cli.opt "DATA_DIR", "data-dir", "d", "optional",  "Data directory",        "Files",      "dir:exists"
cli.opt "SRC",      "src",      "",  "optional",  "Source file",           "Files",      "file:exists"
cli.opt "DEST",     "dest",     "",  "optional",  "Destination file",      "Files",      "file:writable"
cli.opt "EXEC",     "exec",     "",  "optional",  "Program to run",        "Files",      "file:executable"
cli.opt_array "INCLUDE", "include", "I",          "Include directory",     "Files",      "path"

cli.set_config("config", "demo:,shared:,own:")
cli.set_config_strict("own:")
cli.set_path_search("config", "conf")
cli.set_option_env("level", "DEMO_LEVEL")
cli.set_option_env("quiet", "DEMO_QUIET")
cli.set_option_env("notes", "")
cli.complete("host", hosts)
cli.complete("rest", paged_hosts, paged: true)
cli.exclusive("endpoint", "addr")
cli.requires("dest", "src")

cli.run
cli.emit("meta", cli.fd_open("extra") ? '{"extra":true}' : '{"extra":false}')
cli.emit("progress", '{"pct":100}')

longs = %w[config verbose quiet color out notes count ratio enabled tag no-cache key host port endpoint addr id email date
           code level size payload filter shape event data-dir src dest exec include help]
puts JSON.pretty_generate({ "values" => JSON.parse(cli.values_json), "sources" => longs.to_h { |l| [l, cli.source(l)] } })
