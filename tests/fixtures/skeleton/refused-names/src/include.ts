// A module, fields, a function, parameters, a method, a union's tag and
// locals with names the checks of the crate refuse wherever they stand:
// they read `include` as the macro and `unsafe` as the keyword (issue #169).

export interface Config {
  include: string[];
  unsafe: boolean;
  extern: number;
  type: string;
  Type: string;
  type2: string;
}

export type Part = { macro: "file"; include: string } | { macro: "text"; include: string; size: number };

export function include(config: Config, unsafe: string): Config {
  const include = [...config.include, unsafe];
  return { ...config, include, unsafe: !config.unsafe, extern: config.extern + 1 };
}
