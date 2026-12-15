// The conformance demo CLI in TypeScript, importing the published package
// entry point so the shipped type declarations are exercised too.
import { Cli, type CompleteRequest } from 'clyops';

// Completers (spec section 9.2): the DEMO_HOSTS entries, then words-N. They fail when DEMO_HOSTS is unset.
function demoHosts(words: string[]): string[] {
  process.stderr.write('completer ran\n');
  if (process.env.DEMO_HOSTS === undefined) throw new Error('DEMO_HOSTS is unset');
  return [...process.env.DEMO_HOSTS.split(';'), ...(words.length > 0 ? [`words-${words.length}`] : [])];
}
// Library-paged: the library keeps the values starting with the prefix and pages them.
function hosts({ words }: CompleteRequest): string[] {
  return demoHosts(words);
}
// Paged: applies the request's prefix, offset and limit itself.
function pagedHosts({ words, prefix, limit, offset }: CompleteRequest): string[] {
  const matching = demoHosts(words).filter((h) => h.startsWith(prefix)).slice(offset);
  return limit > 0 ? matching.slice(0, limit) : matching;
}

const cli = new Cli({ name: 'demo', root: process.env.DEMO_ROOT });
cli.setDescription('Demo program for the clyops conformance suite. It registers one of every kind of option and argument so that each implementation can be checked against the same help text, schema and resolved values.');
cli.setEpilog('Examples:\n  demo in.txt slow a b --tag x --tag y\n  demo in.txt -vc demo.conf');
cli.requireCommand('sh', 'POSIX shell', 'install dash');
cli.setEffects('idempotent', 'network');
cli.setStdin('Lines to process', 'text/plain');
cli.setStdout('The resolved values', 'application/json');
cli.role('meta', 'out', 'Run metadata, before the values', 'application/json');
cli.role('progress', 'out', 'Progress, one JSON object per line', 'application/x-ndjson',
  '{"type":"object","properties":{"pct":{"type":"number"}}}');
cli.role('extra', 'in', 'Extra lines to process', 'text/plain');

cli.arg('input', 'Input file', '', 'path');
cli.arg('mode', 'Processing mode', 'fast', 'choice:fast,slow');
cli.argVariadic('rest', 'Extra items');

cli.opt('CONFIG',   'config',   'c', 'optional',  'Config file to load',   'Config',     'path');
cli.opt('VERBOSE',  'verbose',  'v', 'flag',      'Enable verbose output', 'Output');
cli.opt('QUIET',    'quiet',    'q', 'flag',      'Suppress output',       'Output');
cli.opt('COLOR',    'color',    '',  'auto',      'When to use color',     'Output',     'choice:auto,always,never');
cli.opt('OUT',      'out',      'o', 'out.txt',   'Output path',           'Output',     'path');
cli.opt('NOTES',    'notes',    '',  'optional',  'Free-form notes. This description is deliberately long so that the help output has to wrap it onto several lines at the default width of one hundred columns.', 'Output');
cli.opt('COUNT',    'count',    'n', '3',         'Number of iterations',  'Options',    'int:1-10');
cli.opt('RATIO',    'ratio',    '',  '0.5',       'Mix ratio',             'Options',    'float:0-1');
cli.opt('ENABLED',  'enabled',  '',  'true',      'Enable processing',     'Options',    'bool');
cli.optArray('TAG', 'tag',      't',              'Tag to attach',         'Options',    'string:1-8');
cli.opt('NO_CACHE', 'no-cache', '',  'flag',      'Disable the cache',     'Options');
cli.opt('KEY',      'key',      'k', '',          'API key',               'Auth',       'secret');
cli.opt('HOST',     'host',     'H', 'localhost', 'Server host',           'Network',    'hostname');
cli.opt('PORT',     'port',     'p', '8080',      'Server port',           'Network',    'port');
cli.opt('ENDPOINT', 'endpoint', '',  'optional',  'Endpoint URL',          'Network',    'url');
cli.opt('ADDR',     'addr',     '',  'optional',  'Bind address',          'Network',    'ip');
cli.opt('ID',       'id',       '',  'optional',  'Request identifier',    'Validation', 'uuid');
cli.opt('EMAIL',    'email',    '',  'optional',  'Contact email',         'Validation', 'email');
cli.opt('DATE',     'date',     '',  'optional',  'Start date',            'Validation', 'date:YYYY-MM-DD');
cli.opt('CODE',     'code',     '',  'optional',  'Three-letter code',     'Validation', 'regex:^[A-Z]{3}$');
cli.opt('LEVEL',    'level',    '',  'optional',  'Level',                 'Validation', 'int');
cli.opt('SIZE',     'size',     '',  'optional',  'Size code',             'Validation', 'string:4');
cli.opt('PAYLOAD',  'payload',  '',  'optional',  'JSON payload',          'Validation', 'json');
cli.opt('FILTER',   'filter',   '',  'optional',  'JSON filter',           'Validation', 'json:{"type":"object"}');
cli.opt('SHAPE',    'shape',    '',  'optional',  'JSON shape',            'Validation', 'json:shape.json');
cli.opt('EVENT',    'event',    '',  'optional',  'JSON event',            'Validation', 'json:https://example.com/event.json');
cli.opt('DATA_DIR', 'data-dir', 'd', 'optional',  'Data directory',        'Files',      'dir:exists');
cli.opt('SRC',      'src',      '',  'optional',  'Source file',           'Files',      'file:exists');
cli.opt('DEST',     'dest',     '',  'optional',  'Destination file',      'Files',      'file:writable');
cli.opt('EXEC',     'exec',     '',  'optional',  'Program to run',        'Files',      'file:executable');
cli.optArray('INCLUDE', 'include', 'I',           'Include directory',     'Files',      'path');

cli.setConfig('config', 'demo:,shared:,own:');
cli.setConfigStrict('own:');
cli.setPathSearch('config', 'conf');
cli.setOptionEnv('level', 'DEMO_LEVEL');
cli.setOptionEnv('quiet', 'DEMO_QUIET');
cli.setOptionEnv('notes', '');
cli.complete('host', hosts);
cli.complete('rest', pagedHosts, { paged: true });
cli.exclusive('endpoint', 'addr');
cli.requires('dest', 'src');

cli.run();
cli.emit('meta', cli.fdOpen('extra') !== null ? '{"extra":true}' : '{"extra":false}');
cli.emit('progress', '{"pct":100}');

const longs = ['config', 'verbose', 'quiet', 'color', 'out', 'notes', 'count', 'ratio', 'enabled', 'tag', 'no-cache', 'key',
  'host', 'port', 'endpoint', 'addr', 'id', 'email', 'date', 'code', 'level', 'size', 'payload', 'filter', 'shape', 'event', 'data-dir', 'src', 'dest', 'exec', 'include', 'help'];
const sources = Object.fromEntries(longs.map((l) => [l, cli.source(l)] as const));
process.stdout.write(JSON.stringify({ values: JSON.parse(cli.valuesJson()), sources }, null, 2) + '\n');
