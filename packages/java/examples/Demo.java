// The conformance demo CLI (spec/conformance/README.md) in Java.
import io.github.wankdanker.clyops.Cli;
import io.github.wankdanker.clyops.CompleteRequest;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

public class Demo {
    // Completers (spec section 9.2): the DEMO_HOSTS entries, then words-N. They fail when DEMO_HOSTS is unset.
    static List<String> demoHosts(List<String> words) {
        System.err.println("completer ran");
        String env = System.getenv("DEMO_HOSTS");
        if (env == null) throw new IllegalStateException("DEMO_HOSTS is unset");
        List<String> out = new ArrayList<>(Arrays.asList(env.split(";", -1)));
        if (!words.isEmpty()) out.add("words-" + words.size());
        return out;
    }

    // Library-paged: the library keeps the values starting with the prefix and pages them.
    static List<String> hosts(CompleteRequest req) {
        return demoHosts(req.words());
    }

    // Paged: applies the request's prefix, offset and limit itself.
    static List<String> pagedHosts(CompleteRequest req) {
        List<String> matching = demoHosts(req.words()).stream().filter(h -> h.startsWith(req.prefix())).skip(req.offset()).toList();
        return req.limit() > 0 ? matching.subList(0, Math.min(req.limit(), matching.size())) : matching;
    }

    public static void main(String[] argv) {
        Cli cli = new Cli("demo").setRoot(System.getenv("DEMO_ROOT"));
        cli.setDescription("Demo program for the clyops conformance suite. It registers one of every kind of option and argument so that each implementation can be checked against the same help text, schema and resolved values.");
        cli.setEpilog("Examples:\n  demo in.txt slow a b --tag x --tag y\n  demo in.txt -vc demo.conf");
        cli.requireCommand("sh", "POSIX shell", "install dash");
        cli.setEffects("idempotent", "network");
        cli.setStdin("Lines to process", "text/plain");
        cli.setStdout("The resolved values", "application/json");
        cli.role("meta", "out", "Run metadata, before the values", "application/json");
        cli.role("progress", "out", "Progress, one JSON object per line", "application/x-ndjson", "{\"type\":\"object\",\"properties\":{\"pct\":{\"type\":\"number\"}}}");
        cli.role("extra", "in", "Extra lines to process", "text/plain");

        cli.arg("input", "Input file", "", "path");
        cli.arg("mode", "Processing mode", "fast", "choice:fast,slow");
        cli.argVariadic("rest", "Extra items");

        cli.opt("CONFIG",   "config",   "c", "optional",  "Config file to load",   "Config",     "path");
        cli.opt("VERBOSE",  "verbose",  "v", "flag",      "Enable verbose output", "Output");
        cli.opt("QUIET",    "quiet",    "q", "flag",      "Suppress output",       "Output");
        cli.opt("COLOR",    "color",    "",  "auto",      "When to use color",     "Output",     "choice:auto,always,never");
        cli.opt("OUT",      "out",      "o", "out.txt",   "Output path",           "Output",     "path");
        cli.opt("NOTES",    "notes",    "",  "optional",  "Free-form notes. This description is deliberately long so that the help output has to wrap it onto several lines at the default width of one hundred columns.", "Output");
        cli.opt("COUNT",    "count",    "n", "3",         "Number of iterations",  "Options",    "int:1-10");
        cli.opt("RATIO",    "ratio",    "",  "0.5",       "Mix ratio",             "Options",    "float:0-1");
        cli.opt("ENABLED",  "enabled",  "",  "true",      "Enable processing",     "Options",    "bool");
        cli.optArray("TAG", "tag",      "t",              "Tag to attach",         "Options",    "string:1-8");
        cli.opt("NO_CACHE", "no-cache", "",  "flag",      "Disable the cache",     "Options");
        cli.opt("KEY",      "key",      "k", "",          "API key",               "Auth",       "secret");
        cli.opt("HOST",     "host",     "H", "localhost", "Server host",           "Network",    "hostname");
        cli.opt("PORT",     "port",     "p", "8080",      "Server port",           "Network",    "port");
        cli.opt("ENDPOINT", "endpoint", "",  "optional",  "Endpoint URL",          "Network",    "url");
        cli.opt("ADDR",     "addr",     "",  "optional",  "Bind address",          "Network",    "ip");
        cli.opt("ID",       "id",       "",  "optional",  "Request identifier",    "Validation", "uuid");
        cli.opt("EMAIL",    "email",    "",  "optional",  "Contact email",         "Validation", "email");
        cli.opt("DATE",     "date",     "",  "optional",  "Start date",            "Validation", "date:YYYY-MM-DD");
        cli.opt("CODE",     "code",     "",  "optional",  "Three-letter code",     "Validation", "regex:^[A-Z]{3}$");
        cli.opt("LEVEL",    "level",    "",  "optional",  "Level",                 "Validation", "int");
        cli.opt("SIZE",     "size",     "",  "optional",  "Size code",             "Validation", "string:4");
        cli.opt("PAYLOAD",  "payload",  "",  "optional",  "JSON payload",          "Validation", "json");
        cli.opt("FILTER",   "filter",   "",  "optional",  "JSON filter",           "Validation", "json:{\"type\":\"object\"}");
        cli.opt("SHAPE",    "shape",    "",  "optional",  "JSON shape",            "Validation", "json:shape.json");
        cli.opt("EVENT",    "event",    "",  "optional",  "JSON event",            "Validation", "json:https://example.com/event.json");
        cli.opt("DATA_DIR", "data-dir", "d", "optional",  "Data directory",        "Files",      "dir:exists");
        cli.opt("SRC",      "src",      "",  "optional",  "Source file",           "Files",      "file:exists");
        cli.opt("DEST",     "dest",     "",  "optional",  "Destination file",      "Files",      "file:writable");
        cli.opt("EXEC",     "exec",     "",  "optional",  "Program to run",        "Files",      "file:executable");
        cli.optArray("INCLUDE", "include", "I",           "Include directory",     "Files",      "path");

        cli.setConfig("config", "demo:,shared:,own:");
        cli.setConfigStrict("own:");
        cli.setPathSearch("config", "conf");
        cli.setOptionEnv("level", "DEMO_LEVEL");
        cli.setOptionEnv("quiet", "DEMO_QUIET");
        cli.setOptionEnv("notes", "");
        cli.complete("host", Demo::hosts);
        cli.complete("rest", true, Demo::pagedHosts);
        cli.exclusive("endpoint", "addr");
        cli.requires("dest", "src");

        cli.run(argv);
        cli.emit("meta", cli.fdOpen("extra") >= 0 ? "{\"extra\":true}" : "{\"extra\":false}");
        cli.emit("progress", "{\"pct\":100}");

        List<String> longs = List.of("config", "verbose", "quiet", "color", "out", "notes", "count", "ratio", "enabled", "tag", "no-cache", "key",
            "host", "port", "endpoint", "addr", "id", "email", "date", "code", "level", "size", "payload", "filter", "shape", "event", "data-dir", "src", "dest", "exec", "include", "help");
        // valuesJson() is already JSON: indent it into the outer object by hand.
        StringBuilder sources = new StringBuilder();
        for (String l : longs) sources.append(sources.length() == 0 ? "" : ",\n").append("    \"").append(l).append("\": \"").append(cli.source(l)).append('"');
        System.out.println("{\n  \"values\": " + cli.valuesJson().replace("\n", "\n  ") + ",\n  \"sources\": {\n" + sources + "\n  }\n}");
    }
}
