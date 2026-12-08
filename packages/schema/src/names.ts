import type { SchemaOption, SchemaArgument } from './types.js';

/** The input key for an option or argument name: `dry-run` -> `dry_run`. */
export function inputKey(name: string): string {
  return name.replace(/-/g, '_');
}

/** Input keys accepted for an option or argument, in order of preference. */
export function inputKeys(item: SchemaOption | SchemaArgument): string[] {
  const variable = 'variableName' in item ? item.variableName : item.name;
  return [...new Set([inputKey(item.name), item.name, variable.toLowerCase()])].filter(Boolean);
}

/**
 * The environment variable an option reads, or null when it reads none (array
 * options and `help`). Schemas from before `env` existed get the same answer
 * from `variableName`.
 */
export function optionEnv(option: SchemaOption): string | null {
  if (option.env !== undefined) return option.env;
  return option.isArray || option.name === 'help' ? null : option.variableName;
}

/** True for a flag option, which takes no value on the command line. */
export function isBareFlag(option: SchemaOption): boolean {
  const choices = [...option.choices].sort().join(',');
  return option.isFlag && choices !== 'false,true';
}
