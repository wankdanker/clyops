package io.github.wankdanker.clyops;

import static org.junit.jupiter.api.Assertions.assertEquals;

import java.io.File;
import java.util.List;
import org.junit.jupiter.api.Test;

/** Path rules in both styles (spec section 6), on every platform. */
class PathTest {
    private static String resolve(String value, String base, boolean win) {
        return Cli.resolvePathIn(value, base, List.of(), win);
    }

    @Test
    void posixPaths() {
        assertEquals("/etc/x.conf", resolve("/etc/x.conf", "/b", false));
        assertEquals("/b/c", resolve("a/../c", "/b", false));
        assertEquals("/b/..\\x", resolve("..\\x", "/b", false));
        assertEquals("/b/C:\\x", resolve("C:\\x", "/b", false));
        assertEquals("/b/x:y", resolve("x:y", "/b", false));
        assertEquals("/a", Cli.dirnameIn("/a/b.conf", false));
        assertEquals("/", Cli.dirnameIn("/b.conf", false));
    }

    @Test
    void windowsAbsoluteValuesPassThrough() {
        for (String v : List.of("C:\\x\\y.conf", "c:/x/y.conf", "\\\\server\\share\\y.conf", "\\x", "/x")) {
            assertEquals(v, resolve(v, "C:\\b", true));
        }
        assertEquals("https://example.com/x", resolve("https://example.com/x", "C:\\b", true));
    }

    @Test
    void windowsRelativeValuesJoinTheBase() {
        assertEquals("C:\\Users\\me\\x.conf", resolve("x.conf", "C:\\Users\\me", true));
        assertEquals("C:\\Users\\x.conf", resolve("..\\x.conf", "C:\\Users\\me", true));
        assertEquals("C:\\Users\\me\\b\\c", resolve("./a/../b/c", "C:/Users/me", true));
        assertEquals("C:\\x", resolve("..\\..\\..\\x", "C:\\a", true));
        assertEquals("C:\\b\\x:y", resolve("x:y", "C:\\b", true));
        assertEquals("\\\\srv\\share\\d\\x", resolve("x", "\\\\srv\\share\\d", true));
        assertEquals("\\\\srv\\share\\x", resolve("..\\..\\x", "\\\\srv\\share\\d", true));
    }

    @Test
    void windowsDirnameAndJoin() {
        assertEquals("C:\\a", Cli.dirnameIn("C:\\a\\b.conf", true));
        assertEquals("C:\\", Cli.dirnameIn("C:\\b.conf", true));
        assertEquals("C:\\a", Cli.dirnameIn("C:/a/b.conf", true));
        assertEquals("\\\\srv\\share\\", Cli.dirnameIn("\\\\srv\\share\\b.conf", true));
        assertEquals(".", Cli.dirnameIn("b.conf", true));
        assertEquals("D:\\x", Cli.joinNormIn("C:\\a", "D:\\x", true));
    }

    @Test
    void publicResolvePathFollowsThisPlatform() {
        if (File.separatorChar == '\\') {
            assertEquals("C:\\Users\\me\\x.conf", Cli.resolvePath("x.conf", "C:\\Users\\me", List.of()));
        } else {
            assertEquals("/b/C:\\x", Cli.resolvePath("C:\\x", "/b", List.of()));
        }
    }
}
