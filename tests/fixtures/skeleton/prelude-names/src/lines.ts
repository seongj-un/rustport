// A function called `process`: the skeleton names it `process_`, since the
// checks refuse a bare `process` inside a macro call. Imported under its
// own name and under an alias.

export function process(line: string): string {
  return line.trim();
}

export function processAll(lines: string[]): string[] {
  return lines.map((l) => process(l));
}
