# frozen_string_literal: true

require "minitest/autorun"
require_relative "../lib/clyops"

class ClyopsTest < Minitest::Test
  def make
    cli = Clyops::Cli.new(name: "t", env: {}, cwd: "/work", root: "/root")
    cli.arg "file", "File", "", "path"
    cli.opt "COUNT", "count", "n", "2", "Count", "Options", "int:1-5"
    cli.opt "FAST", "fast", "f", "flag", "Fast"
    cli.opt_array "TAG", "tag", "t", "Tags"
    cli
  end

  def test_parse_returns_typed_values
    cli = make
    assert_equal "ok", cli.parse(["a.txt", "-fn", "4", "-t", "x", "--tag=y"]).status
    assert_equal "/work/a.txt", cli.values.file
    assert_equal 4, cli.values.COUNT
    assert_same true, cli.values.FAST
    assert_equal %w[x y], cli.values["TAG"]
    assert cli.set?("--fast")
    assert_equal "cli", cli.source("count")
    assert_equal "unset", cli.source("nope")
  end

  def test_parse_reports_errors_and_help
    result = make.parse(["a", "--count", "9"])
    assert_equal ["error", "--count must be <= 5, got 9"], [result.status, result.error]
    assert_equal "help", make.parse(["--help"]).status
    assert_equal "Unknown option: --bogus", make.parse(["a", "--bogus"]).error
  end

  def test_run_exits
    err = assert_raises(SystemExit) { capture_io { make.run(["a", "--bogus"]) } }
    assert_equal 1, err.status
  end

  def test_environment_by_variable_name
    cli = Clyops::Cli.new(name: "t", env: { "COUNT" => "3" }).opt("COUNT", "count", "", "1", "Count", "Options", "int")
    cli.parse([])
    assert_equal [3, "env"], [cli.values.COUNT, cli.source("count")]
  end

  def test_registration_errors
    err = assert_raises(Clyops::DefinitionError) { Clyops::Cli.new.opt("A", "a", "", "", "A", "Options", "nope") }
    assert_equal "Unknown validation rule 'nope' for --a", err.message
    assert_raises(Clyops::DefinitionError) { Clyops::Cli.new.arg_variadic("r", "R").arg("x", "X") }
  end

  def test_validate
    assert_same true, Clyops.validate("ON", "bool", "v")
    assert_equal(-2.5, Clyops.validate("-2.5", "float:-3", "v"))
    assert_equal 0.5, Clyops.validate(".5", "float:.1-1", "v")
    err = assert_raises(Clyops::ValidationError) { Clyops.validate("abcd", "string:-3", "--s") }
    assert_equal "--s must be at most 3 characters, got 4", err.message
    # $ must not match before a trailing newline
    assert_raises(Clyops::ValidationError) { Clyops.validate("abc@example.com\n", "email", "e") }
    assert_equal "héllo", Clyops.validate("héllo", "string:5", "s")
    assert_equal "text: >=2 chars", Clyops.describe_rule("string:2-")
  end

  def test_resolve_path
    assert_equal "-", Clyops.resolve_path("-", "/b")
    assert_equal "s3://bucket/key", Clyops.resolve_path("s3://bucket/key", "/b")
    assert_equal "/b/x", Clyops.resolve_path("../x", "/b/c")
    assert_equal "/abs", Clyops.resolve_path("/abs", "/b")
  end

  def test_wrap_text
    assert_equal ["aa bb", "cc", "", "supercalifragilistic", "dd"], Clyops.wrap_text("aa bb cc\n\nsupercalifragilistic dd", 5)
  end

  def test_json
    cli = make
    cli.parse(["a"])
    assert_equal({ "COUNT" => 2, "FAST" => false, "TAG" => [], "HELP" => false, "file" => "/work/a" }, JSON.parse(cli.values_json))
    assert_includes cli.values_json, %("TAG": [],)
    assert_includes cli.json_schema, %("requiredCommands": [])
    assert_nil cli.completion_script("powershell")
  end

  def test_new_registration_errors
    assert_raises(Clyops::DefinitionError) { Clyops::Cli.new(name: "t").set_effects("sideways") }
    err = assert_raises(Clyops::DefinitionError) { Clyops::Cli.new(name: "t").opt("A", "a", "", "flag", "A").exclusive("a", "b") }
    assert_equal "Unknown option --b in constraint", err.message
    err = assert_raises(Clyops::DefinitionError) { Clyops::Cli.new(name: "t").arg("x", "X").command("c", "C") }
    assert_equal "Cannot mix commands and positional arguments", err.message
  end

  def test_secret_values_are_masked
    cli = Clyops::Cli.new(name: "t", env: {})
    cli.opt "TOKEN", "token", "", "", "Token", "Auth", "secret:string:3-"
    assert_equal "ok", cli.parse(["--token", "abcd"]).status
    assert_equal "abcd", cli.values.TOKEN
    assert_equal "***", JSON.parse(cli.values_json)["TOKEN"]
    option = JSON.parse(cli.json_schema)["options"][0]
    assert_equal [true, "string:3-"], [option["secret"], option["validation"]]
  end

  def test_relationships
    make2 = lambda do |env = {}|
      cli = Clyops::Cli.new(name: "t", env: env)
      cli.opt("A", "a", "a", "flag", "A").opt("B", "b", "b", "flag", "B").opt("C", "c", "c", "optional", "C")
      cli.exclusive("a", "b").requires("c", "a").one_of("a", "b", "c")
    end
    assert_equal "Options --a and --b cannot be used together", make2.().parse(["-a", "-b"]).error
    assert_equal "ok", make2.().parse(["-a", "--no-b"]).status
    assert_equal "Option --c requires --a", make2.().parse(["-c", "x"]).error
    assert_equal "ok", make2.({ "A" => "true" }).parse(["-c", "x"]).status
    assert_equal "One of --a, --b, --c is required", make2.().parse([]).error
  end

  def test_commands
    cli = Clyops::Cli.new(name: "m", env: {})
    cli.opt "CONFIG", "config", "c", "optional", "Config", "Global"
    migrate = cli.command("db", "Database").command("migrate", "Migrate")
    migrate.opt "TO", "to", "", "optional", "Target", "Options", "int"
    migrate.arg "name", "Name", "all"
    assert_equal "ok", cli.parse(["db", "-c", "x", "migrate", "--to", "3"]).status
    assert_equal %w[db migrate], cli.command_path
    assert_equal [3, "x", %w[db migrate]], [cli.values.TO, cli.values.CONFIG, cli.values.command]
    assert_equal "Unknown option: --to", cli.parse(["--to", "3", "db", "migrate"]).error
    assert_equal "Missing command", cli.parse(["db"]).error
    assert_equal "Unknown command: seed", cli.parse(%w[db seed]).error
    assert_equal "help", cli.parse(%w[db migrate -h]).status
    assert cli.usage.start_with?("Usage: m db migrate [<name>] [OPTIONS]")
    assert_equal "to", JSON.parse(cli.json_schema)["commands"][0]["commands"][0]["options"][0]["name"]
  end

  def test_role_registration_errors
    cli = -> { Clyops::Cli.new(name: "t", env: {}) }
    [
      [-> { cli.().role("7up", "out", "X") }, "Invalid role name '7up'"],
      [-> { cli.().role("a:b", "out", "X") }, "Invalid role name 'a:b'"],
      [-> { cli.().role("log", "both", "X") }, "Unknown role direction 'both'"],
      [-> { cli.().role("log", "out", "X").role("log", "in", "Y") }, "Duplicate role 'log'"]
    ].each do |register, message|
      assert_equal message, assert_raises(Clyops::DefinitionError, &register).message
    end
  end

  def test_role_schema_hash_or_text
    cli = Clyops::Cli.new(name: "t", env: {}).role("meta", "out", "A", "application/json", { "type" => "object" })
    cli.role("extra", "in", "B", "", '{"type":"string"}')
    assert_equal [
      { "name" => "meta", "direction" => "out", "description" => "A", "contentType" => "application/json",
        "schema" => { "type" => "object" } },
      { "name" => "extra", "direction" => "in", "description" => "B", "contentType" => "",
        "schema" => { "type" => "string" } }
    ], JSON.parse(cli.json_schema)["roles"]
  end

  def test_role_emit_and_forward_follow_the_mapping
    require "tempfile"
    Tempfile.create("clyops-fd") do |file|
      fd = file.fileno
      build = lambda do |env|
        c = Clyops::Cli.new(name: "t", env: env).role("progress", "out", "Progress").role("extra", "in", "Extra")
        assert_equal "ok", c.parse([]).status
        c
      end
      unmapped = build.({})
      assert_nil unmapped.fd_open("progress")
      unmapped.emit("progress", { "pct" => 1 })
      assert_equal "", unmapped.forward_fds("progress")
      cli = build.({ "CLYOPS_FDS" => "progress:#{fd}, extra:999, log:#{fd}" })
      assert_equal fd, cli.fd_open("progress")
      assert_nil cli.fd_open("extra")
      assert_nil cli.fd_open("log")
      cli.emit("progress", { "pct" => 50 })
      cli.emit("progress", "plain text")
      cli.emit("progress", "ends with newline\n")
      assert_equal "progress:#{fd},log:#{fd}", cli.forward_fds("progress", "extra", "log", "nope")
      assert_equal "Unknown role 'nope'", assert_raises(Clyops::DefinitionError) { cli.emit("nope", "x") }.message
      assert_equal "Role 'extra' is not an output", assert_raises(Clyops::DefinitionError) { cli.emit("extra", "x") }.message
      assert_equal "{\"pct\":50}\nplain text\nends with newline\n", File.read(file.path)
    end
  end

  def test_role_mapping_is_read_once_and_removed
    ENV["CLYOPS_FDS"] = "progress:2"
    cli = Clyops::Cli.new(name: "t").role("progress", "out", "Progress")
    cli.parse([])
    assert_nil ENV["CLYOPS_FDS"]
    cli.parse([])
    assert_equal 2, cli.fd_open("progress")
  ensure
    ENV.delete("CLYOPS_FDS")
  end

  def test_role_lookup_follows_the_selected_command
    cli = Clyops::Cli.new(name: "m", env: { "CLYOPS_FDS" => "progress:2,plan:2" }).role("progress", "out", "Progress")
    db = cli.command("db", "Database")
    db.command("migrate", "Migrate").role("plan", "out", "Migration plan")
    db.command("status", "Status")
    cli.parse(%w[db status])
    assert_equal 2, cli.fd_open("progress")
    assert_nil cli.fd_open("plan")
    cli.parse(%w[db migrate])
    assert_equal 2, cli.fd_open("plan")
    assert_includes cli.usage, "\nOutput [plan]: Migration plan\n"
    refute_includes cli.usage, "[progress]"
  end

  def test_complete_registration_errors
    cli = make
    err = assert_raises(Clyops::DefinitionError) { cli.complete("nope") { [] } }
    assert_equal "Unknown option or argument 'nope' for complete", err.message
    err = assert_raises(Clyops::DefinitionError) { cli.complete("fast", ->(_request) { [] }) }
    assert_equal "Flag --fast takes no value to complete", err.message
    assert_same cli, cli.complete("file") { [] }.complete("tag", ->(_request) { [] })
  end

  def test_complete_values_sanitized_with_fallback
    calls = []
    cli = make
    cli.complete("count") do |request|
      calls << request
      ["a", "", "b c", "d,e", "f\tg", "a", "h"]
    end
    cli.complete("tag") { [] }
    cli.complete("file") { raise "no" }
    assert_equal "ok", cli.parse(["x", "-n", "4"]).status
    schema = JSON.parse(cli.json_schema)
    assert_empty calls
    assert_equal [true, false, true, false], schema["options"].map { |o| o["dynamic"] }
    assert_same true, schema["arguments"][0]["dynamic"]
    data = cli.completion_data(%w[x y])
    assert_includes data, "opt\t--count\t-n\tvalue\tchoice\ta,h\tCount\n"
    assert_includes data, "opt\t--tag\t-t\tvalue\tchoice\t-\tTags\n"
    assert_includes data, "arg\tfile\tsingle\tfile\t-\tFile\n"
    assert_equal [Clyops::CompleteRequest.new(words: %w[x y], prefix: "", limit: 0, offset: 0)], calls
  end

  def test_complete_gets_words_after_commands
    cli = Clyops::Cli.new(name: "m", env: {})
    cli.opt "HOST", "host", "", "optional", "Host"
    cli.complete("host") { |request| ["top"] + request.words }
    migrate = cli.command("db", "Database").command("migrate", "Migrate")
    migrate.arg "name", "Name", "all"
    migrate.complete("name") { |request| request.words.map { |w| "w:#{w}" } }
    data = cli.completion_data(%w[db migrate --host x])
    assert_includes data, "skip\t2\n"
    assert_includes data, "opt\t--host\t-\tvalue\tchoice\ttop,--host,x\tHost\n"
    assert_includes data, "arg\tname\tsingle\tchoice\tw:--host,w:x\tName\n"
  end

  def page(values, more) = Clyops::ValuesPage.new(values: values, more: more)

  def test_complete_values_pages_unless_paged
    all = ["alpha", "beta", "albert", "has space", "a,b", "alpha", ""]
    cli = make.complete("count") { all }
    assert_equal page(["alpha", "beta", "albert", "has space", "a,b"], false), cli.complete_values("count", "", 10, 0)
    assert_equal page(["alpha"], true), cli.complete_values("count", "al", 1, 0)
    assert_equal page(["albert"], false), cli.complete_values("count", "al", 1, 1)
    seen = []
    paged = make.complete("count", paged: true) do |request|
      seen << request
      %w[x y z].take(request.limit)
    end
    assert_equal page(%w[x y], true), paged.complete_values("count", "q", 2, 40, ["-f"])
    assert_equal [Clyops::CompleteRequest.new(words: ["-f"], prefix: "q", limit: 3, offset: 40)], seen
    # Registering again replaces the completer and its mode.
    paged.complete("count") { ["only"] }
    assert_equal page(["only"], false), paged.complete_values("count", "", 5, 0)
    assert_equal '{"values":["only"],"more":false}', paged.complete_values("count", "", 5, 0).to_json
    err = assert_raises(ArgumentError) { make.complete_values("count", "", 5, 0) }
    assert_equal "No completer for 'count'", err.message
    err = assert_raises(ArgumentError) { make.complete("count") { raise "x" }.complete_values("count", "", 5, 0) }
    assert_equal "Completer for 'count' failed", err.message
    # Shell completion keeps at most 1000 values.
    many = make.complete("count") { (0...1500).map { |i| "v#{i}" } }
    line = many.completion_data.split("\n").find { |l| l.start_with?("opt\t--count") }
    assert_equal 1000, line.split("\t")[5].split(",").length
  end

  def test_complete_values_follows_commands
    cli = Clyops::Cli.new(name: "t", env: {})
    db = cli.command("db", "Database")
    db.opt("URL", "url", "", "optional", "URL").complete("url") { ["pg:main"] }
    db.command("migrate", "Migrate").arg("target", "Target").complete("target", &:words)
    assert_equal page(["pg:main"], false), cli.complete_values("url", "", 5, 0, %w[db migrate])
    assert_equal page(%w[-n x], false), cli.complete_values("target", "", 5, 0, %w[db migrate -n x])
    err = assert_raises(ArgumentError) { cli.complete_values("target", "", 5, 0, ["db"]) }
    assert_equal "No completer for 'target'", err.message
    err = assert_raises(ArgumentError) { cli.complete_values("url", "", 5, 0, []) }
    assert_equal "No completer for 'url'", err.message
  end

  # Path rules in both styles (spec section 6), on every platform.
  def test_posix_paths
    assert_equal "/etc/x.conf", Clyops.resolve_path_in("/etc/x.conf", "/b", [], false)
    assert_equal "/b/c", Clyops.resolve_path_in("a/../c", "/b", [], false)
    assert_equal "/b/..\\x", Clyops.resolve_path_in("..\\x", "/b", [], false)
    assert_equal "/b/C:\\x", Clyops.resolve_path_in("C:\\x", "/b", [], false)
    assert_equal "/b/x:y", Clyops.resolve_path_in("x:y", "/b", [], false)
    assert_equal "/a", Clyops.dirname_in("/a/b.conf", false)
    assert_equal "/", Clyops.dirname_in("/b.conf", false)
    assert_equal ".", Clyops.dirname_in("b.conf", false)
  end

  def test_windows_absolute_values_pass_through
    ["C:\\x\\y.conf", "c:/x/y.conf", "\\\\server\\share\\y.conf", "\\x", "/x"].each do |v|
      assert_equal v, Clyops.resolve_path_in(v, "C:\\b", [], true)
    end
    assert_equal "https://example.com/x", Clyops.resolve_path_in("https://example.com/x", "C:\\b", [], true)
  end

  def test_windows_relative_values_join_the_base
    assert_equal "C:\\Users\\me\\x.conf", Clyops.resolve_path_in("x.conf", "C:\\Users\\me", [], true)
    assert_equal "C:\\Users\\x.conf", Clyops.resolve_path_in("..\\x.conf", "C:\\Users\\me", [], true)
    assert_equal "C:\\Users\\me\\b\\c", Clyops.resolve_path_in("./a/../b/c", "C:/Users/me", [], true)
    assert_equal "C:\\x", Clyops.resolve_path_in("..\\..\\..\\x", "C:\\a", [], true)
    assert_equal "C:\\b\\x:y", Clyops.resolve_path_in("x:y", "C:\\b", [], true)
    assert_equal "\\\\srv\\share\\d\\x", Clyops.resolve_path_in("x", "\\\\srv\\share\\d", [], true)
    assert_equal "\\\\srv\\share\\x", Clyops.resolve_path_in("..\\..\\x", "\\\\srv\\share\\d", [], true)
  end

  def test_windows_dirname_and_join
    assert_equal "C:\\a", Clyops.dirname_in("C:\\a\\b.conf", true)
    assert_equal "C:\\", Clyops.dirname_in("C:\\b.conf", true)
    assert_equal "C:\\a", Clyops.dirname_in("C:/a/b.conf", true)
    assert_equal "\\\\srv\\share\\", Clyops.dirname_in("\\\\srv\\share\\b.conf", true)
    assert_equal ".", Clyops.dirname_in("b.conf", true)
    assert_equal "D:\\x", Clyops.join_norm_in("C:\\a", "D:\\x", true)
  end

  def test_public_resolve_path_follows_this_platform
    if Clyops::WINDOWS
      assert_equal "C:\\Users\\me\\x.conf", Clyops.resolve_path("x.conf", "C:\\Users\\me")
    else
      assert_equal "/b/C:\\x", Clyops.resolve_path("C:\\x", "/b")
    end
  end
end
