// Path resolution (spec section 6). Windows rules apply when running on Windows. The helpers take
// the style as a parameter so both are tested on every platform; POSIX keeps node:path's behavior.
import * as fs from 'node:fs';
import * as path from 'node:path';

/** Whether paths follow the Windows rules of spec section 6 on this platform. */
export const WINDOWS = process.platform === 'win32';

const SCHEME = /^[A-Za-z][A-Za-z0-9+.-]+:/;

function isSep(c: string | undefined, win: boolean): boolean {
  return c === '/' || (win && c === '\\');
}

/**
 * Split `p` into its absolute prefix and the rest, or undefined when it is relative. POSIX: `/`.
 * Windows: a drive root (`C:\`, `C:/`), a UNC share (`\\server\share\`), or a single leading
 * separator. The prefix is returned normalized (`/` on POSIX, `\` separators on Windows).
 */
export function splitRoot(p: string, win: boolean): [string, string] | undefined {
  if (!win) return p.startsWith('/') ? ['/', p.slice(1)] : undefined;
  if (/^[A-Za-z]:[\\/]/.test(p)) return [`${p[0]}:\\`, p.slice(3)];
  if (isSep(p[0], true) && isSep(p[1], true)) {
    const unc = /^([^\\/]+)[\\/]([^\\/]+)(?:[\\/]([\s\S]*))?$/.exec(p.slice(2));
    if (unc) return [`\\\\${unc[1]}\\${unc[2]}\\`, unc[3] ?? ''];
  }
  return isSep(p[0], true) ? ['\\', p.slice(1)] : undefined;
}

/** Whether `p` is absolute in the given style. */
export function isAbsoluteIn(p: string, win: boolean): boolean {
  return splitRoot(p, win) !== undefined;
}

/** The directory part of `p` in the given style (`.` when it has none). */
export function dirnameIn(p: string, win: boolean): string {
  if (!win) return path.posix.dirname(p);
  const [prefix, rest] = splitRoot(p, true) ?? ['', p];
  const i = Math.max(rest.lastIndexOf('/'), rest.lastIndexOf('\\'));
  if (i >= 0) return prefix + rest.slice(0, i);
  return prefix || '.';
}

/** `value` joined onto `base` unless absolute, normalized lexically (no symlinks). */
export function joinNormIn(base: string, value: string, win: boolean): string {
  if (!win) return path.posix.resolve(base, value);
  const joined = isAbsoluteIn(value, true) ? value : `${base}/${value}`;
  const [prefix, rest] = splitRoot(joined, true) ?? ['', joined];
  const parts: string[] = [];
  for (const part of rest.split(/[\\/]/)) {
    if (part === '' || part === '.') continue;
    if (part === '..') parts.pop();
    else parts.push(part);
  }
  return prefix + parts.join('\\');
}

/** {@link resolvePath} in the given style. */
export function resolvePathIn(value: string, base: string, searchDirs: string[], win: boolean): string {
  if (!value || ['-', 'disabled', 'optional'].includes(value)) return value;
  if (isAbsoluteIn(value, win) || SCHEME.test(value)) return value;
  const fromBase = joinNormIn(base, value, win);
  const bare = !/^\.\.?(\/|$)/.test(win ? value.replace(/\\/g, '/') : value);
  if (bare && searchDirs.length > 0 && !fs.existsSync(fromBase)) {
    for (const dir of searchDirs) {
      const candidate = joinNormIn(dir, value, win);
      if (fs.existsSync(candidate)) return candidate;
    }
  }
  return fromBase;
}

/** The directory part of `p` on this platform. */
export function dirname(p: string): string {
  return dirnameIn(p, WINDOWS);
}

/** `value` joined onto `base` unless absolute, normalized lexically, on this platform. */
export function joinNorm(base: string, value: string): string {
  return joinNormIn(base, value, WINDOWS);
}
