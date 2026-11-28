/* Path rules in both styles (spec section 6), on every platform. Builds the library source into
 * this file to reach its internal helpers. */
#include "../src/clyops.c"

static int failures;

static void check(char* got, const char* want, int line) {
    if (strcmp(got, want) != 0) {
        fprintf(stderr, "not ok - %s:%d: got '%s', want '%s'\n", __FILE__, line, got, want);
        failures++;
    }
    free(got);
}

#define RESOLVE(value, base, win, want) check(resolve_path_in(value, base, NULL, win), want, __LINE__)
#define DIRNAME(path, win, want) check(dirname_in(path, win), want, __LINE__)

static void test_posix_paths(void) {
    RESOLVE("/etc/x.conf", "/b", 0, "/etc/x.conf");
    RESOLVE("a/../c", "/b", 0, "/b/c");
    RESOLVE("..\\x", "/b", 0, "/b/..\\x");
    RESOLVE("C:\\x", "/b", 0, "/b/C:\\x");
    RESOLVE("x:y", "/b", 0, "/b/x:y");
    DIRNAME("/a/b.conf", 0, "/a");
    DIRNAME("/b.conf", 0, "/");
    DIRNAME("b.conf", 0, ".");
}

static void test_windows_absolute_values_pass_through(void) {
    const char* values[] = {"C:\\x\\y.conf", "c:/x/y.conf", "\\\\server\\share\\y.conf", "\\x", "/x"};
    for (size_t i = 0; i < sizeof values / sizeof *values; i++) RESOLVE(values[i], "C:\\b", 1, values[i]);
    RESOLVE("https://example.com/x", "C:\\b", 1, "https://example.com/x");
}

static void test_windows_relative_values_join_the_base(void) {
    RESOLVE("x.conf", "C:\\Users\\me", 1, "C:\\Users\\me\\x.conf");
    RESOLVE("..\\x.conf", "C:\\Users\\me", 1, "C:\\Users\\x.conf");
    RESOLVE("./a/../b/c", "C:/Users/me", 1, "C:\\Users\\me\\b\\c");
    RESOLVE("..\\..\\..\\x", "C:\\a", 1, "C:\\x");
    RESOLVE("x:y", "C:\\b", 1, "C:\\b\\x:y");
    RESOLVE("x", "\\\\srv\\share\\d", 1, "\\\\srv\\share\\d\\x");
    RESOLVE("..\\..\\x", "\\\\srv\\share\\d", 1, "\\\\srv\\share\\x");
}

static void test_windows_dirname_and_join(void) {
    DIRNAME("C:\\a\\b.conf", 1, "C:\\a");
    DIRNAME("C:\\b.conf", 1, "C:\\");
    DIRNAME("C:/a/b.conf", 1, "C:\\a");
    DIRNAME("\\\\srv\\share\\b.conf", 1, "\\\\srv\\share\\");
    DIRNAME("b.conf", 1, ".");
    check(join_norm_in("C:\\a", "D:\\x", 1), "D:\\x", __LINE__);
}

static void test_public_style_follows_this_platform(void) {
    if (WINDOWS) check(resolve_path("x.conf", "C:\\Users\\me", NULL), "C:\\Users\\me\\x.conf", __LINE__);
    else check(resolve_path("C:\\x", "/b", NULL), "/b/C:\\x", __LINE__);
}

int main(void) {
    test_posix_paths();
    test_windows_absolute_values_pass_through();
    test_windows_relative_values_join_the_base();
    test_windows_dirname_and_join();
    test_public_style_follows_this_platform();
    if (failures) {
        fprintf(stderr, "%d failed\n", failures);
        return 1;
    }
    puts("paths: all passed");
    return 0;
}
