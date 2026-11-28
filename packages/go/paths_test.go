package clyops

import "testing"

// Path rules in both styles (spec section 6), on every platform.

func eqPath(t *testing.T, got, want string) {
	t.Helper()
	if got != want {
		t.Errorf("got %q, want %q", got, want)
	}
}

func TestPathPosix(t *testing.T) {
	eqPath(t, resolvePathIn("/etc/x.conf", "/b", nil, false), "/etc/x.conf")
	eqPath(t, resolvePathIn("a/../c", "/b", nil, false), "/b/c")
	eqPath(t, resolvePathIn(`..\x`, "/b", nil, false), `/b/..\x`)
	eqPath(t, resolvePathIn(`C:\x`, "/b", nil, false), `/b/C:\x`)
	eqPath(t, resolvePathIn("x:y", "/b", nil, false), "/b/x:y")
	eqPath(t, dirnameIn("/a/b.conf", false), "/a")
	eqPath(t, dirnameIn("/b.conf", false), "/")
	eqPath(t, dirnameIn("b.conf", false), ".")
}

func TestPathWindowsAbsoluteValuesPassThrough(t *testing.T) {
	for _, v := range []string{`C:\x\y.conf`, "c:/x/y.conf", `\\server\share\y.conf`, `\x`, "/x"} {
		eqPath(t, resolvePathIn(v, `C:\b`, nil, true), v)
	}
	eqPath(t, resolvePathIn("https://example.com/x", `C:\b`, nil, true), "https://example.com/x")
}

func TestPathWindowsRelativeValuesJoinTheBase(t *testing.T) {
	eqPath(t, resolvePathIn("x.conf", `C:\Users\me`, nil, true), `C:\Users\me\x.conf`)
	eqPath(t, resolvePathIn(`..\x.conf`, `C:\Users\me`, nil, true), `C:\Users\x.conf`)
	eqPath(t, resolvePathIn("./a/../b/c", "C:/Users/me", nil, true), `C:\Users\me\b\c`)
	eqPath(t, resolvePathIn(`..\..\..\x`, `C:\a`, nil, true), `C:\x`)
	eqPath(t, resolvePathIn("x:y", `C:\b`, nil, true), `C:\b\x:y`)
	eqPath(t, resolvePathIn("x", `\\srv\share\d`, nil, true), `\\srv\share\d\x`)
	eqPath(t, resolvePathIn(`..\..\x`, `\\srv\share\d`, nil, true), `\\srv\share\x`)
}

func TestPathWindowsDirnameAndJoin(t *testing.T) {
	eqPath(t, dirnameIn(`C:\a\b.conf`, true), `C:\a`)
	eqPath(t, dirnameIn(`C:\b.conf`, true), `C:\`)
	eqPath(t, dirnameIn("C:/a/b.conf", true), `C:\a`)
	eqPath(t, dirnameIn(`\\srv\share\b.conf`, true), `\\srv\share\`)
	eqPath(t, dirnameIn("b.conf", true), ".")
	eqPath(t, joinNormIn(`C:\a`, `D:\x`, true), `D:\x`)
}

func TestPathPublicFollowsThisPlatform(t *testing.T) {
	if windows {
		eqPath(t, ResolvePath("x.conf", `C:\Users\me`, nil), `C:\Users\me\x.conf`)
	} else {
		eqPath(t, ResolvePath(`C:\x`, "/b", nil), `/b/C:\x`)
	}
}
