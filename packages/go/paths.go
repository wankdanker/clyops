package clyops

import (
	posix "path"
	"runtime"
	"strings"
)

// Windows path rules (spec section 6) apply when running on Windows. The helpers take the style
// as a parameter so both are tested on every platform; POSIX keeps package path's behavior.
var windows = runtime.GOOS == "windows"

func isSep(c byte, win bool) bool {
	return c == '/' || (win && c == '\\')
}

func lastSep(s string, win bool) int {
	if win {
		return strings.LastIndexAny(s, `/\`)
	}
	return strings.LastIndexByte(s, '/')
}

// splitRoot splits p into its absolute prefix and the rest; ok is false when p is relative.
// POSIX: "/". Windows: a drive root (`C:\`, `C:/`), a UNC share (`\\server\share\`), or a single
// leading separator. The prefix is normalized (`\` separators on Windows).
func splitRoot(p string, win bool) (prefix, rest string, ok bool) {
	if !win {
		if strings.HasPrefix(p, "/") {
			return "/", p[1:], true
		}
		return "", p, false
	}
	if len(p) >= 3 && isASCIILetter(p[0]) && p[1] == ':' && isSep(p[2], true) {
		return p[:1] + `:\`, p[3:], true
	}
	if len(p) >= 2 && isSep(p[0], true) && isSep(p[1], true) {
		// Separators are one byte either way, so the split of a normalized copy lines up with p.
		parts := strings.SplitN(strings.ReplaceAll(p[2:], `\`, "/"), "/", 3)
		if len(parts) >= 2 && parts[0] != "" && parts[1] != "" {
			rest := ""
			if len(parts) == 3 {
				rest = p[len(p)-len(parts[2]):]
			}
			return `\\` + parts[0] + `\` + parts[1] + `\`, rest, true
		}
	}
	if len(p) >= 1 && isSep(p[0], true) {
		return `\`, p[1:], true
	}
	return "", p, false
}

func isASCIILetter(c byte) bool {
	return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z')
}

func isAbsoluteIn(p string, win bool) bool {
	_, _, ok := splitRoot(p, win)
	return ok
}

func dirnameIn(p string, win bool) string {
	if !win {
		return posix.Dir(p)
	}
	prefix, rest, _ := splitRoot(p, true)
	if i := lastSep(rest, true); i >= 0 {
		return prefix + rest[:i]
	}
	if prefix != "" {
		return prefix
	}
	return "."
}

// joinNormIn joins value onto base unless it is absolute, normalizing lexically (no symlinks).
func joinNormIn(base, value string, win bool) string {
	if !win {
		if posix.IsAbs(value) {
			return posix.Clean(value)
		}
		return posix.Join(base, value)
	}
	joined := value
	if !isAbsoluteIn(value, true) {
		joined = base + "/" + value
	}
	prefix, rest, _ := splitRoot(joined, true)
	var parts []string
	for _, part := range strings.FieldsFunc(rest, func(r rune) bool { return r == '/' || r == '\\' }) {
		switch part {
		case ".":
		case "..":
			if len(parts) > 0 {
				parts = parts[:len(parts)-1]
			}
		default:
			parts = append(parts, part)
		}
	}
	return prefix + strings.Join(parts, `\`)
}

func resolvePathIn(value, base string, searchDirs []string, win bool) string {
	if value == "" || value == "-" || value == "disabled" || value == "optional" {
		return value
	}
	if isAbsoluteIn(value, win) || reScheme.MatchString(value) {
		return value
	}
	fromBase := joinNormIn(base, value, win)
	v := value
	if win {
		v = strings.ReplaceAll(value, `\`, "/")
	}
	if !reDotRel.MatchString(v) && len(searchDirs) > 0 && !exists(fromBase) {
		for _, dir := range searchDirs {
			if candidate := joinNormIn(dir, value, win); exists(candidate) {
				return candidate
			}
		}
	}
	return fromBase
}

func dirname(p string) string { return dirnameIn(p, windows) }

func joinNorm(base, value string) string { return joinNormIn(base, value, windows) }
