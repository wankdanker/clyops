import json
import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src"))
import clyops  # noqa: E402
from clyops import (  # noqa: E402
    Cli,
    CompleteRequest,
    ValidationError,
    ValuesPage,
    describe_rule,
    resolve_path,
    validate,
    wrap_text,
)


def make():
    cli = Cli(name="t", env={}, cwd="/work", root="/root")
    cli.arg("file", "File", rule="path")
    cli.opt("COUNT", "count", "n", "2", "Count", rule="int:1-5")
    cli.opt("FAST", "fast", "f", "flag", "Fast")
    cli.opt_array("TAG", "tag", "t", "Tags")
    return cli


class CliTest(unittest.TestCase):
    def test_parse_returns_typed_values(self):
        cli = make()
        self.assertEqual(cli.parse(["a.txt", "-fn", "4", "-t", "x", "--tag=y"]).status, "ok")
        self.assertEqual(cli.values.file, "/work/a.txt")
        self.assertEqual(cli.values.COUNT, 4)
        self.assertIs(cli.values.FAST, True)
        self.assertEqual(cli.values.TAG, ["x", "y"])
        self.assertTrue(cli.is_set("--fast"))
        self.assertEqual(cli.source("count"), "cli")

    def test_parse_reports_errors_and_help(self):
        result = make().parse(["a", "--count", "9"])
        self.assertEqual((result.status, result.error), ("error", "--count must be <= 5, got 9"))
        self.assertEqual(make().parse(["--help"]).status, "help")

    def test_run_exits(self):
        with self.assertRaises(SystemExit) as ctx:
            make().run(["a", "--bogus"])
        self.assertEqual(ctx.exception.code, 1)

    def test_environment_by_variable_name(self):
        cli = Cli(name="t", env={"COUNT": "3"}).opt("COUNT", "count", "", "1", "Count", rule="int")
        cli.parse([])
        self.assertEqual((cli.values.COUNT, cli.source("count")), (3, "env"))

    def test_registration_errors(self):
        with self.assertRaisesRegex(ValueError, "Unknown validation rule 'nope' for --a"):
            Cli().opt("A", "a", "", "", "A", rule="nope")
        with self.assertRaisesRegex(ValueError, "after a variadic"):
            Cli().arg_variadic("r", "R").arg("x", "X")

    def test_validate(self):
        self.assertIs(validate("ON", "bool", "v"), True)
        self.assertEqual(validate("-2.5", "float:-3", "v"), -2.5)
        with self.assertRaisesRegex(ValidationError, "--s must be at most 3 characters, got 4"):
            validate("abcd", "string:-3", "--s")
        # $ must not match before a trailing newline
        with self.assertRaises(ValidationError):
            validate("abc@example.com\n", "email", "e")
        self.assertEqual(describe_rule("string:2-"), "text: >=2 chars")

    def test_resolve_path(self):
        self.assertEqual(resolve_path("-", "/b"), "-")
        self.assertEqual(resolve_path("s3://bucket/key", "/b"), "s3://bucket/key")
        self.assertEqual(resolve_path("../x", "/b/c"), "/b/x")

    def test_wrap_text(self):
        self.assertEqual(wrap_text("aa bb cc\n\nsupercalifragilistic dd", 5),
                         ["aa bb", "cc", "", "supercalifragilistic", "dd"])

    def test_new_registration_errors(self):
        with self.assertRaisesRegex(ValueError, "Unknown effect 'sideways'"):
            Cli(name="t").set_effects("sideways")
        with self.assertRaisesRegex(ValueError, "Unknown option --b in constraint"):
            Cli(name="t").opt("A", "a", "", "flag", "A").exclusive("a", "b")
        with self.assertRaisesRegex(ValueError, "Cannot mix commands and positional arguments"):
            Cli(name="t").arg("x", "X").command("c", "C")

    def test_secret_values_are_masked(self):
        cli = Cli(name="t", env={})
        cli.opt("TOKEN", "token", "", "", "Token", "Auth", "secret:string:3-")
        self.assertEqual(cli.parse(["--token", "abcd"]).status, "ok")
        self.assertEqual(cli.values.TOKEN, "abcd")
        self.assertEqual(json.loads(cli.values_json())["TOKEN"], "***")
        schema = json.loads(cli.json_schema())
        self.assertTrue(schema["options"][0]["secret"])
        self.assertEqual(schema["options"][0]["validation"], "string:3-")

    def test_relationships(self):
        def make2(env=None):
            cli = Cli(name="t", env=env or {})
            cli.opt("A", "a", "a", "flag", "A").opt("B", "b", "b", "flag", "B").opt("C", "c", "c", "optional", "C")
            return cli.exclusive("a", "b").requires("c", "a").one_of("a", "b", "c")
        self.assertEqual(make2().parse(["-a", "-b"]).error, "Options --a and --b cannot be used together")
        self.assertEqual(make2().parse(["-a", "--no-b"]).status, "ok")
        self.assertEqual(make2().parse(["-c", "x"]).error, "Option --c requires --a")
        self.assertEqual(make2({"A": "true"}).parse(["-c", "x"]).status, "ok")
        self.assertEqual(make2().parse([]).error, "One of --a, --b, --c is required")

    def test_commands(self):
        cli = Cli(name="m", env={})
        cli.opt("CONFIG", "config", "c", "optional", "Config", "Global")
        migrate = cli.command("db", "Database").command("migrate", "Migrate")
        migrate.opt("TO", "to", "", "optional", "Target", "Options", "int")
        migrate.arg("name", "Name", "all")
        self.assertEqual(cli.parse(["db", "-c", "x", "migrate", "--to", "3"]).status, "ok")
        self.assertEqual(cli.command_path, ["db", "migrate"])
        self.assertEqual(cli.values.command, ["db", "migrate"])
        self.assertEqual(cli.values.TO, 3)
        self.assertEqual(cli.values.CONFIG, "x")
        self.assertEqual(cli.parse(["--to", "3", "db", "migrate"]).error, "Unknown option: --to")
        self.assertEqual(cli.parse(["db"]).error, "Missing command")
        self.assertEqual(cli.parse(["db", "seed"]).error, "Unknown command: seed")
        self.assertEqual(cli.parse(["db", "migrate", "-h"]).status, "help")
        self.assertTrue(cli.usage().startswith("Usage: m db migrate [<name>] [OPTIONS]"))
        schema = json.loads(cli.json_schema())
        self.assertEqual(schema["commands"][0]["commands"][0]["options"][0]["name"], "to")

    def test_role_registration_errors(self):
        def cli():
            return Cli(name="t", env={})
        for build, message in [
            (lambda: cli().role("7up", "out", "X"), "Invalid role name '7up'"),
            (lambda: cli().role("a:b", "out", "X"), "Invalid role name 'a:b'"),
            (lambda: cli().role("log", "both", "X"), "Unknown role direction 'both'"),
            (lambda: cli().role("log", "out", "X").role("log", "in", "Y"), "Duplicate role 'log'"),
        ]:
            with self.assertRaisesRegex(ValueError, message):
                build()
        cli().role("progress", "out", "X").role("my.role-2_x", "in", "Y")

    def test_role_schema_dict_or_text(self):
        cli = Cli(name="t", env={}).role("meta", "out", "A", "application/json", {"type": "object"})
        cli.role("extra", "in", "B", schema='{"type":"string"}')
        self.assertEqual(json.loads(cli.json_schema())["roles"], [
            {"name": "meta", "direction": "out", "description": "A", "contentType": "application/json",
             "schema": {"type": "object"}},
            {"name": "extra", "direction": "in", "description": "B", "contentType": "", "schema": {"type": "string"}},
        ])

    def test_role_emit_and_forward_follow_the_mapping(self):
        import tempfile
        with tempfile.TemporaryFile("w+") as fh:
            fd = fh.fileno()

            def make(env):
                c = Cli(name="t", env=env).role("progress", "out", "Progress").role("extra", "in", "Extra")
                self.assertEqual(c.parse([]).status, "ok")
                return c
            unmapped = make({})
            self.assertIsNone(unmapped.fd_open("progress"))
            unmapped.emit("progress", {"pct": 1})
            self.assertEqual(unmapped.forward_fds("progress"), "")
            cli = make({"CLYOPS_FDS": f"progress:{fd}, extra:999, log:{fd}"})
            self.assertEqual(cli.fd_open("progress"), fd)
            self.assertIsNone(cli.fd_open("extra"))
            self.assertIsNone(cli.fd_open("log"))
            cli.emit("progress", {"pct": 50})
            cli.emit("progress", "plain text")
            cli.emit("progress", "ends with newline\n")
            self.assertEqual(cli.forward_fds("progress", "extra", "log", "nope"), f"progress:{fd},log:{fd}")
            with self.assertRaisesRegex(ValueError, "Unknown role 'nope'"):
                cli.emit("nope", "x")
            with self.assertRaisesRegex(ValueError, "Role 'extra' is not an output"):
                cli.emit("extra", "x")
            fh.seek(0)
            self.assertEqual(fh.read(), '{"pct":50}\nplain text\nends with newline\n')

    def test_role_mapping_is_read_once_and_removed(self):
        os.environ["CLYOPS_FDS"] = "progress:2"
        cli = Cli(name="t").role("progress", "out", "Progress")
        cli.parse([])
        self.assertNotIn("CLYOPS_FDS", os.environ)
        cli.parse([])
        self.assertEqual(cli.fd_open("progress"), 2)
        os.environ["CLYOPS_FDS"] = "other:5"
        Cli(name="t", env={"CLYOPS_FDS": "progress:2"}).parse([])
        self.assertEqual(os.environ.pop("CLYOPS_FDS"), "other:5")

    def test_role_scope_and_help(self):
        cli = Cli(name="m", env={"CLYOPS_FDS": "progress:2,plan:2"}).role("progress", "out", "Progress")
        db = cli.command("db", "Database")
        db.command("migrate", "Migrate").role("plan", "out", "Migration plan")
        db.command("status", "Status")
        cli.parse(["db", "status"])
        self.assertEqual(cli.fd_open("progress"), 2)
        self.assertIsNone(cli.fd_open("plan"))
        cli.parse(["db", "migrate"])
        self.assertEqual(cli.fd_open("plan"), 2)
        self.assertIn("\nOutput [plan]: Migration plan\n", cli.usage())
        self.assertNotIn("[progress]", cli.usage())

    def test_complete_registration_errors(self):
        cli = make()
        with self.assertRaisesRegex(ValueError, "^Unknown option or argument 'nope' for complete$"):
            cli.complete("nope", lambda words: [])
        with self.assertRaisesRegex(ValueError, "^Flag --fast takes no value to complete$"):
            cli.complete("fast", lambda words: [])
        self.assertIs(cli.complete("file", lambda words: []).complete("tag", lambda words: []), cli)

    def test_complete_values_sanitized_with_fallback(self):
        calls = []

        def values(request):
            calls.append(request)
            return ["a", "", "b c", "d,e", "f\tg", "a", "h"]

        def fails(request):
            raise RuntimeError("no")

        cli = make()
        cli.complete("count", values)
        cli.complete("tag", lambda words: [])
        cli.complete("file", fails)
        self.assertEqual(cli.parse(["x", "-n", "4"]).status, "ok")
        self.assertEqual(calls, [])
        schema = json.loads(cli.json_schema())
        self.assertEqual(calls, [])
        self.assertEqual([o["dynamic"] for o in schema["options"]], [True, False, True, False])
        self.assertIs(schema["arguments"][0]["dynamic"], True)
        data = cli.completion_data(["x", "y"])
        self.assertIn("opt\t--count\t-n\tvalue\tchoice\ta,h\tCount\n", data)
        self.assertIn("opt\t--tag\t-t\tvalue\tchoice\t-\tTags\n", data)
        self.assertIn("arg\tfile\tsingle\tfile\t-\tFile\n", data)
        self.assertEqual(calls, [CompleteRequest(["x", "y"], "", 0, 0)])

    def test_complete_gets_words_after_commands(self):
        cli = Cli(name="m", env={})
        cli.opt("HOST", "host", "", "optional", "Host")
        cli.complete("host", lambda request: ["top"] + request.words)
        migrate = cli.command("db", "Database").command("migrate", "Migrate")
        migrate.arg("name", "Name", "all")
        migrate.complete("name", lambda request: [f"w:{w}" for w in request.words])
        data = cli.completion_data(["db", "migrate", "--host", "x"])
        self.assertIn("skip\t2\n", data)
        self.assertIn("opt\t--host\t-\tvalue\tchoice\ttop,--host,x\tHost\n", data)
        self.assertIn("arg\tname\tsingle\tchoice\tw:--host,w:x\tName\n", data)

    def test_complete_values_pages_unless_paged(self):
        everything = ["alpha", "beta", "albert", "has space", "a,b", "alpha", ""]
        cli = make().complete("count", lambda request: everything)
        page = ValuesPage(["alpha", "beta", "albert", "has space", "a,b"], False)
        self.assertEqual(cli.complete_values("count", "", 10, 0), page)
        self.assertEqual(cli.complete_values("count", "al", 1, 0), ValuesPage(["alpha"], True))
        self.assertEqual(cli.complete_values("count", "al", 1, 1), ValuesPage(["albert"], False))
        seen = []

        def paged_values(request):
            seen.append(request)
            return ["x", "y", "z"][:request.limit]

        paged = make().complete("count", paged_values, paged=True)
        self.assertEqual(paged.complete_values("count", "q", 2, 40, ["-f"]), ValuesPage(["x", "y"], True))
        self.assertEqual(seen, [CompleteRequest(["-f"], "q", 3, 40)])
        # Registering again replaces the completer and its mode.
        paged.complete("count", lambda request: ["only"])
        self.assertEqual(paged.complete_values("count", "", 5, 0), ValuesPage(["only"], False))
        self.assertEqual(paged.complete_values("count", "", 5, 0).to_json(), '{"values":["only"],"more":false}')
        with self.assertRaisesRegex(ValueError, "^No completer for 'count'$"):
            make().complete_values("count", "", 5, 0)

        def fails(request):
            raise RuntimeError("x")

        with self.assertRaisesRegex(ValueError, "^Completer for 'count' failed$"):
            make().complete("count", fails).complete_values("count", "", 5, 0)
        # Shell completion keeps at most 1000 values.
        many = make().complete("count", lambda request: [f"v{i}" for i in range(1500)])
        line = next(x for x in many.completion_data().split("\n") if x.startswith("opt\t--count"))
        self.assertEqual(len(line.split("\t")[5].split(",")), 1000)

    def test_complete_values_follows_commands(self):
        cli = Cli(name="t", env={})
        db = cli.command("db", "Database")
        db.opt("URL", "url", "", "optional", "URL").complete("url", lambda request: ["pg:main"])
        db.command("migrate", "Migrate").arg("target", "Target").complete("target", lambda request: request.words)
        self.assertEqual(cli.complete_values("url", "", 5, 0, ["db", "migrate"]), ValuesPage(["pg:main"], False))
        self.assertEqual(cli.complete_values("target", "", 5, 0, ["db", "migrate", "-n", "x"]), ValuesPage(["-n", "x"], False))
        with self.assertRaisesRegex(ValueError, "^No completer for 'target'$"):
            cli.complete_values("target", "", 5, 0, ["db"])
        with self.assertRaisesRegex(ValueError, "^No completer for 'url'$"):
            cli.complete_values("url", "", 5, 0, [])


class PathTest(unittest.TestCase):
    """Path rules in both styles (spec section 6), on every platform."""

    def test_posix_paths(self):
        resolve = clyops._resolve_path_in
        self.assertEqual(resolve("/etc/x.conf", "/b", [], False), "/etc/x.conf")
        self.assertEqual(resolve("a/../c", "/b", [], False), "/b/c")
        self.assertEqual(resolve("..\\x", "/b", [], False), "/b/..\\x")
        self.assertEqual(resolve("C:\\x", "/b", [], False), "/b/C:\\x")
        self.assertEqual(resolve("x:y", "/b", [], False), "/b/x:y")
        self.assertEqual(clyops._dirname_in("/a/b.conf", False), "/a")
        self.assertEqual(clyops._dirname_in("/b.conf", False), "/")

    def test_windows_absolute_values_pass_through(self):
        for v in ["C:\\x\\y.conf", "c:/x/y.conf", "\\\\server\\share\\y.conf", "\\x", "/x"]:
            self.assertEqual(clyops._resolve_path_in(v, "C:\\b", [], True), v)
        self.assertEqual(clyops._resolve_path_in("https://example.com/x", "C:\\b", [], True), "https://example.com/x")

    def test_windows_relative_values_join_the_base(self):
        resolve = clyops._resolve_path_in
        self.assertEqual(resolve("x.conf", "C:\\Users\\me", [], True), "C:\\Users\\me\\x.conf")
        self.assertEqual(resolve("..\\x.conf", "C:\\Users\\me", [], True), "C:\\Users\\x.conf")
        self.assertEqual(resolve("./a/../b/c", "C:/Users/me", [], True), "C:\\Users\\me\\b\\c")
        self.assertEqual(resolve("..\\..\\..\\x", "C:\\a", [], True), "C:\\x")
        self.assertEqual(resolve("x:y", "C:\\b", [], True), "C:\\b\\x:y")
        self.assertEqual(resolve("x", "\\\\srv\\share\\d", [], True), "\\\\srv\\share\\d\\x")
        self.assertEqual(resolve("..\\..\\x", "\\\\srv\\share\\d", [], True), "\\\\srv\\share\\x")

    def test_windows_dirname_and_join(self):
        self.assertEqual(clyops._dirname_in("C:\\a\\b.conf", True), "C:\\a")
        self.assertEqual(clyops._dirname_in("C:\\b.conf", True), "C:\\")
        self.assertEqual(clyops._dirname_in("C:/a/b.conf", True), "C:\\a")
        self.assertEqual(clyops._dirname_in("\\\\srv\\share\\b.conf", True), "\\\\srv\\share\\")
        self.assertEqual(clyops._dirname_in("b.conf", True), ".")
        self.assertEqual(clyops._join_norm_in("C:\\a", "D:\\x", True), "D:\\x")

    def test_public_resolve_path_follows_this_platform(self):
        if os.name == "nt":
            self.assertEqual(resolve_path("x.conf", "C:\\Users\\me"), "C:\\Users\\me\\x.conf")
        else:
            self.assertEqual(resolve_path("C:\\x", "/b"), "/b/C:\\x")


if __name__ == "__main__":
    unittest.main()
