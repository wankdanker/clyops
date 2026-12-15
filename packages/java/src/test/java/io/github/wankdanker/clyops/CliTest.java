package io.github.wankdanker.clyops;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.math.BigInteger;
import java.util.List;
import java.util.Map;
import org.junit.jupiter.api.Test;

class CliTest {
    private static Cli make() {
        Cli cli = new Cli("t").setCwd("/work").setRoot("/root").setEnv(Map.of());
        cli.arg("file", "File", "", "path");
        cli.opt("COUNT", "count", "n", "2", "Count", "Options", "int:1-5");
        cli.opt("FAST", "fast", "f", "flag", "Fast");
        cli.optArray("TAG", "tag", "t", "Tags");
        return cli;
    }

    @Test
    void parseReturnsTypedValues() {
        Cli cli = make();
        assertEquals("ok", cli.parse("a.txt", "-fn", "4", "-t", "x", "--tag=y").status());
        Values v = cli.values();
        assertEquals("/work/a.txt", v.getString("file"));
        assertEquals(4, v.getInt("COUNT"));
        assertEquals(4L, v.get("COUNT"));
        assertTrue(v.getBool("FAST"));
        assertEquals(List.of("x", "y"), v.getStrings("TAG"));
        assertTrue(cli.isSet("--fast"));
        assertEquals("cli", cli.source("count"));
        assertEquals("unset", cli.source("nope"));
    }

    @Test
    void parseReportsErrorsAndHelp() {
        ParseResult r = make().parse("a", "--count", "9");
        assertEquals("error", r.status());
        assertEquals("--count must be <= 5, got 9", r.error());
        assertEquals("help", make().parse("--help").status());
        assertEquals("Unknown option: --bogus", make().parse("a", "--bogus").error());
    }

    @Test
    void environmentByVariableName() {
        Cli cli = new Cli("t").setEnv(Map.of("COUNT", "3")).opt("COUNT", "count", "", "1", "Count", "Options", "int");
        cli.parse();
        assertEquals(3, cli.values().getInt("COUNT"));
        assertEquals("env", cli.source("count"));
    }

    @Test
    void registrationErrors() {
        IllegalArgumentException e = assertThrows(IllegalArgumentException.class, () -> new Cli("t").opt("A", "a", "", "", "A", "Options", "nope"));
        assertEquals("Unknown validation rule 'nope' for --a", e.getMessage());
        assertThrows(IllegalArgumentException.class, () -> new Cli("t").argVariadic("r", "R").arg("x", "X", ""));
    }

    @Test
    void validate() {
        assertEquals(Boolean.TRUE, Cli.validate("ON", "bool", "v"));
        assertEquals(-2.5, Cli.validate("-2.5", "float:-3", "v"));
        assertEquals(0.5, Cli.validate(".5", "float:.1-1", "v"));
        assertEquals(new BigInteger("123456789012345678901234567890"), Cli.validate("123456789012345678901234567890", "int", "v"));
        assertEquals("--s must be at most 3 characters, got 4", assertThrows(ValidationError.class, () -> Cli.validate("abcd", "string:-3", "--s")).getMessage());
        // $ must not match before a trailing newline
        assertThrows(ValidationError.class, () -> Cli.validate("abc@example.com\n", "email", "e"));
        assertEquals("héllo😀", Cli.validate("héllo😀", "string:6", "s"), "lengths count characters");
        assertEquals("text: >=2 chars", Cli.describeRule("string:2-"));
    }

    @Test
    void resolvePath() {
        assertEquals("-", Cli.resolvePath("-", "/b", List.of()));
        assertEquals("s3://bucket/key", Cli.resolvePath("s3://bucket/key", "/b", List.of()));
        assertEquals("/b/x", Cli.resolvePath("../x", "/b/c", List.of()));
        assertEquals("/abs", Cli.resolvePath("/abs", "/b", List.of()));
    }

    @Test
    void wrapText() {
        assertEquals(List.of("aa bb", "cc", "", "supercalifragilistic", "dd"), Cli.wrapText("aa bb cc\n\nsupercalifragilistic dd", 5));
    }

    @Test
    void json() {
        Cli cli = make().setDescription("Quote \" and tab\t");
        cli.parse("a");
        assertEquals("{\n  \"COUNT\": 2,\n  \"FAST\": false,\n  \"TAG\": [],\n  \"HELP\": false,\n  \"file\": \"/work/a\"\n}", cli.valuesJson());
        assertTrue(cli.jsonSchema().contains("\"description\": \"Quote \\\" and tab\\t\""));
        assertTrue(cli.jsonSchema().contains("\"requiredCommands\": []"));
        assertNull(cli.completionScript("powershell"));
        assertTrue(cli.completionScript("bash").contains("_clyops_t"));
    }

    @Test
    void newRegistrationErrors() {
        assertEquals("Unknown effect 'sideways'",
            assertThrows(IllegalArgumentException.class, () -> new Cli("t").setEffects("sideways")).getMessage());
        assertEquals("Unknown option --b in constraint",
            assertThrows(IllegalArgumentException.class, () -> new Cli("t").opt("A", "a", "", "flag", "A").exclusive("a", "b")).getMessage());
        assertEquals("Unknown option --b for optionEnv",
            assertThrows(IllegalArgumentException.class, () -> new Cli("t").opt("A", "a", "", "flag", "A").setOptionEnv("b", "")).getMessage());
        assertEquals("Cannot mix commands and positional arguments",
            assertThrows(IllegalArgumentException.class, () -> new Cli("t").arg("x", "X", "").command("c", "C")).getMessage());
    }

    @Test
    void secretValuesAreMasked() {
        Cli cli = new Cli("t").setEnv(Map.of());
        cli.opt("TOKEN", "token", "", "", "Token", "Auth", "secret:string:3-");
        assertEquals("ok", cli.parse("--token", "abcd").status());
        assertEquals("abcd", cli.values().getString("TOKEN"));
        assertTrue(cli.valuesJson().contains("\"TOKEN\": \"***\""));
        assertTrue(cli.jsonSchema().contains("\"validation\": \"string:3-\""));
        assertTrue(cli.jsonSchema().contains("\"secret\": true"));
    }

    private static Cli related(Map<String, String> env) {
        Cli cli = new Cli("t").setEnv(env);
        cli.opt("A", "a", "a", "flag", "A").opt("B", "b", "b", "flag", "B").opt("C", "c", "c", "optional", "C");
        return cli.exclusive("a", "b").requires("c", "a").oneOf("a", "b", "c");
    }

    @Test
    void relationships() {
        assertEquals("Options --a and --b cannot be used together", related(Map.of()).parse("-a", "-b").error());
        assertEquals("ok", related(Map.of()).parse("-a", "--no-b").status());
        assertEquals("Option --c requires --a", related(Map.of()).parse("-c", "x").error());
        assertEquals("ok", related(Map.of("A", "true")).parse("-c", "x").status());
        assertEquals("One of --a, --b, --c is required", related(Map.of()).parse().error());
    }

    @Test
    void commands() {
        Cli cli = new Cli("m").setEnv(Map.of());
        cli.opt("CONFIG", "config", "c", "optional", "Config", "Global");
        Cli migrate = cli.command("db", "Database").command("migrate", "Migrate");
        migrate.opt("TO", "to", "", "optional", "Target", "Options", "int");
        migrate.arg("name", "Name", "all");
        assertEquals("ok", cli.parse("db", "-c", "x", "migrate", "--to", "3").status());
        assertEquals(List.of("db", "migrate"), cli.commandPath());
        assertEquals(3, cli.values().getInt("TO"));
        assertEquals("x", cli.values().getString("CONFIG"));
        assertEquals("Unknown option: --to", cli.parse("--to", "3", "db", "migrate").error());
        assertEquals("Missing command", cli.parse("db").error());
        assertEquals("Unknown command: seed", cli.parse("db", "seed").error());
        assertEquals("help", cli.parse("db", "migrate", "-h").status());
        assertTrue(cli.usage().startsWith("Usage: m db migrate [<name>] [OPTIONS]"));
    }

    @Test
    void roleRegistrationErrors() {
        Map<String, Runnable> cases = new java.util.LinkedHashMap<>();
        cases.put("Invalid role name '7up'", () -> new Cli("t").role("7up", "out", "X"));
        cases.put("Invalid role name 'a:b'", () -> new Cli("t").role("a:b", "out", "X"));
        cases.put("Unknown role direction 'both'", () -> new Cli("t").role("log", "both", "X"));
        cases.put("Strict config prefix 'x:' is not a config prefix", () -> new Cli("t").setConfig("config", "a:").setConfigStrict("x:"));
        cases.put("Duplicate role 'log'", () -> new Cli("t").role("log", "out", "X").role("log", "in", "Y"));
        cases.forEach((message, register) ->
            assertEquals(message, assertThrows(IllegalArgumentException.class, register::run).getMessage()));
    }

    @Test
    void roleSchemaIsEmbeddedJson() {
        Cli cli = new Cli("t").setEnv(Map.of()).role("meta", "out", "A", "application/json", "{\"type\":\"object\"}").role("extra", "in", "B");
        String compact = cli.jsonSchema().replaceAll("\\s+", "");
        assertTrue(compact.contains("\"roles\":[{\"name\":\"meta\",\"direction\":\"out\",\"description\":\"A\",\"contentType\":\"application/json\",\"schema\":{\"type\":\"object\"}},{\"name\":\"extra\",\"direction\":\"in\",\"description\":\"B\",\"contentType\":\"\",\"schema\":null}]"), compact);
    }

    @Test
    void roleHelpersFollowTheMappingAndSelectedCommand() {
        Cli cli = new Cli("m").setEnv(Map.of("CLYOPS_FDS", "progress:2, plan:2, extra:999")).role("progress", "out", "Progress", "application/x-ndjson");
        Cli db = cli.command("db", "Database");
        db.command("migrate", "Migrate").role("plan", "out", "Migration plan").role("extra", "in", "Plan file");
        db.command("status", "Status");
        assertEquals("ok", cli.parse("db", "status").status());
        assertEquals(2, cli.fdOpen("progress"));
        assertEquals(-1, cli.fdOpen("plan"), "declared on a sibling");
        assertEquals("ok", cli.parse("db", "migrate").status());
        assertEquals(2, cli.fdOpen("plan"));
        assertEquals(-1, cli.fdOpen("extra"), "mapped but not open");
        assertEquals("progress:2,plan:2", cli.forwardFds("progress", "plan", "extra", "nope"));
        String usage = cli.usage();
        assertTrue(usage.contains("\nOutput [plan]: Migration plan\n"), usage);
        assertTrue(!usage.contains("[progress]"));
        assertEquals("Unknown role 'log'", assertThrows(IllegalArgumentException.class, () -> cli.emit("log", "x")).getMessage());
        assertEquals("Role 'extra' is not an output", assertThrows(IllegalArgumentException.class, () -> cli.emit("extra", "x")).getMessage());
        Cli unmapped = new Cli("t").setEnv(Map.of()).role("progress", "out", "Progress");
        unmapped.parse();
        assertEquals(-1, unmapped.fdOpen("progress"));
        assertEquals("", unmapped.forwardFds("progress"));
        unmapped.emit("progress", "nothing happens");
    }


    @Test
    void completeRegistrationErrors() {
        IllegalArgumentException e = assertThrows(IllegalArgumentException.class, () -> make().complete("nope", w -> List.of()));
        assertEquals("Unknown option or argument 'nope' for complete", e.getMessage());
        e = assertThrows(IllegalArgumentException.class, () -> make().complete("fast", w -> List.of()));
        assertEquals("Flag --fast takes no value to complete", e.getMessage());
    }

    @Test
    void completersListValuesOnlyForCompletion() {
        int[] calls = {0};
        List<CompleteRequest> seen = new java.util.ArrayList<>();
        Cli cli = make();
        cli.complete("count", req -> {
            calls[0]++;
            seen.add(req);
            List<String> out = new java.util.ArrayList<>(List.of("first"));
            out.addAll(req.words());
            out.addAll(java.util.Arrays.asList("", "a,b", "a b", "tab\there", "cr\rx", null, "first"));
            return out;
        });
        cli.complete("tag", w -> {
            calls[0]++;
            throw new Exception("unavailable");
        });
        cli.complete("file", w -> {
            calls[0]++;
            return List.of();
        });
        assertEquals("ok", cli.parse("a.txt", "--count", "4").status());
        cli.usage();
        String schema = cli.jsonSchema();
        assertEquals(0, calls[0]);
        assertTrue(schema.contains("\"schema\": null,\n      \"dynamic\": true\n"), schema);
        assertTrue(schema.contains("\"secret\": false,\n      \"dynamic\": true\n"), schema);
        assertTrue(schema.contains("\"secret\": false,\n      \"dynamic\": false\n"), schema);
        String data = cli.completionData(List.of("x", "-v"));
        assertEquals(3, calls[0]);
        assertTrue(data.contains("opt\t--count\t-n\tvalue\tchoice\tfirst,x,-v\t"), data);
        assertEquals(List.of(new CompleteRequest(List.of("x", "-v"), "", 0, 0)), seen);
        assertTrue(data.contains("opt\t--tag\t-t\tvalue\tdefault\t-\t"), data);
        assertTrue(data.contains("arg\tfile\tsingle\tchoice\t-\tFile\n"), data);
    }

    @Test
    void completersGetTheWordsAfterTheCommands() {
        Cli cli = new Cli("m").opt("URL", "url", "", "optional", "URL");
        cli.complete("url", req -> java.util.stream.Stream.concat(java.util.stream.Stream.of("top"), req.words().stream()).toList());
        Cli db = cli.command("db", "Database").arg("name", "Name", "main");
        db.complete("name", req -> java.util.stream.Stream.concat(java.util.stream.Stream.of("n"), req.words().stream()).toList());
        String data = cli.completionData(List.of("db", "y"));
        assertTrue(data.contains("skip\t1\n"), data);
        assertTrue(data.contains("opt\t--url\t-\tvalue\tchoice\ttop,y\t"), data);
        assertTrue(data.contains("arg\tname\tsingle\tchoice\tn,y\t"), data);
    }

    @Test
    void completeValuesPagesForTheCompleterUnlessItIsPaged() {
        List<String> all = java.util.Arrays.asList("alpha", "beta", "albert", "has space", "a,b", "alpha", "", null);
        Cli cli = make().complete("count", req -> all);
        assertEquals(new ValuesPage(List.of("alpha", "beta", "albert", "has space", "a,b"), false), cli.completeValues("count", "", 10, 0, List.of()));
        assertEquals(new ValuesPage(List.of("alpha"), true), cli.completeValues("count", "al", 1, 0, List.of()));
        assertEquals(new ValuesPage(List.of("albert"), false), cli.completeValues("count", "al", 1, 1, List.of()));
        List<CompleteRequest> seen = new java.util.ArrayList<>();
        Cli paged = make().complete("count", true, req -> {
            seen.add(req);
            return List.of("x", "y", "z").subList(0, Math.min(3, req.limit()));
        });
        assertEquals(new ValuesPage(List.of("x", "y"), true), paged.completeValues("count", "q", 2, 40, List.of("-f")));
        assertEquals(List.of(new CompleteRequest(List.of("-f"), "q", 3, 40)), seen);
        // Registering again replaces the completer and its mode.
        paged.complete("count", req -> List.of("only"));
        assertEquals(new ValuesPage(List.of("only"), false), paged.completeValues("count", "", 5, 0, List.of()));
        RuntimeException e = assertThrows(IllegalArgumentException.class, () -> make().completeValues("count", "", 5, 0, List.of()));
        assertEquals("No completer for 'count'", e.getMessage());
        e = assertThrows(IllegalStateException.class, () -> make().complete("count", req -> {
            throw new Exception("x");
        }).completeValues("count", "", 5, 0, List.of()));
        assertEquals("Completer for 'count' failed", e.getMessage());
        // Shell completion keeps at most 1000 values.
        Cli many = make().complete("count", req -> java.util.stream.IntStream.range(0, 1500).mapToObj(i -> "v" + i).toList());
        String line = many.completionData().lines().filter(l -> l.startsWith("opt\t--count")).findFirst().orElseThrow();
        assertEquals(1000, line.split("\t")[5].split(",").length);
    }

    @Test
    void completeValuesFollowsCommands() {
        Cli cli = new Cli("t").setEnv(Map.of());
        Cli db = cli.command("db", "Database").opt("URL", "url", "", "optional", "URL");
        db.complete("url", req -> List.of("pg:main"));
        db.command("migrate", "Migrate").arg("target", "Target", "").complete("target", CompleteRequest::words);
        assertEquals(new ValuesPage(List.of("pg:main"), false), cli.completeValues("url", "", 5, 0, List.of("db", "migrate")));
        assertEquals(new ValuesPage(List.of("-n", "x"), false), cli.completeValues("target", "", 5, 0, List.of("db", "migrate", "-n", "x")));
        RuntimeException e = assertThrows(IllegalArgumentException.class, () -> cli.completeValues("target", "", 5, 0, List.of("db")));
        assertEquals("No completer for 'target'", e.getMessage());
        e = assertThrows(IllegalArgumentException.class, () -> cli.completeValues("url", "", 5, 0, List.of()));
        assertEquals("No completer for 'url'", e.getMessage());
    }
}
