// Path rules in both styles (spec section 6), on every platform.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { WINDOWS, dirnameIn, joinNormIn, resolvePathIn } from '../dist/esm/paths.js';
import { resolvePath } from 'clyops';

test('POSIX paths', () => {
  assert.equal(resolvePathIn('/etc/x.conf', '/b', [], false), '/etc/x.conf');
  assert.equal(resolvePathIn('a/../c', '/b', [], false), '/b/c');
  assert.equal(resolvePathIn('..\\x', '/b', [], false), '/b/..\\x');
  assert.equal(resolvePathIn('C:\\x', '/b', [], false), '/b/C:\\x');
  assert.equal(resolvePathIn('x:y', '/b', [], false), '/b/x:y');
  assert.equal(dirnameIn('/a/b.conf', false), '/a');
  assert.equal(dirnameIn('/b.conf', false), '/');
  assert.equal(dirnameIn('b.conf', false), '.');
});

test('Windows absolute values pass through', () => {
  for (const v of ['C:\\x\\y.conf', 'c:/x/y.conf', '\\\\server\\share\\y.conf', '\\x', '/x']) {
    assert.equal(resolvePathIn(v, 'C:\\b', [], true), v);
  }
  assert.equal(resolvePathIn('https://example.com/x', 'C:\\b', [], true), 'https://example.com/x');
});

test('Windows relative values join the base', () => {
  assert.equal(resolvePathIn('x.conf', 'C:\\Users\\me', [], true), 'C:\\Users\\me\\x.conf');
  assert.equal(resolvePathIn('..\\x.conf', 'C:\\Users\\me', [], true), 'C:\\Users\\x.conf');
  assert.equal(resolvePathIn('./a/../b/c', 'C:/Users/me', [], true), 'C:\\Users\\me\\b\\c');
  assert.equal(resolvePathIn('..\\..\\..\\x', 'C:\\a', [], true), 'C:\\x');
  assert.equal(resolvePathIn('x:y', 'C:\\b', [], true), 'C:\\b\\x:y');
  assert.equal(resolvePathIn('x', '\\\\srv\\share\\d', [], true), '\\\\srv\\share\\d\\x');
  assert.equal(resolvePathIn('..\\..\\x', '\\\\srv\\share\\d', [], true), '\\\\srv\\share\\x');
});

test('Windows dirname and join', () => {
  assert.equal(dirnameIn('C:\\a\\b.conf', true), 'C:\\a');
  assert.equal(dirnameIn('C:\\b.conf', true), 'C:\\');
  assert.equal(dirnameIn('C:/a/b.conf', true), 'C:\\a');
  assert.equal(dirnameIn('\\\\srv\\share\\b.conf', true), '\\\\srv\\share\\');
  assert.equal(dirnameIn('b.conf', true), '.');
  assert.equal(joinNormIn('C:\\a', 'D:\\x', true), 'D:\\x');
});

test('the public resolvePath follows this platform', () => {
  if (WINDOWS) assert.equal(resolvePath('x.conf', 'C:\\Users\\me'), 'C:\\Users\\me\\x.conf');
  else assert.equal(resolvePath('C:\\x', '/b'), '/b/C:\\x');
});
