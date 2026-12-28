// The Node APIs the runtime (`src/js.rs`) has, for the types of what they
// give (issue #159). The rest of Node is `any` or not declared, which the
// checker reads as `any` too. A project's own `@types/node` goes before
// these declarations.

declare var process: RustportNode.Process;

declare namespace RustportNode {
  // `process.argv[2]` of a program run without arguments is `undefined`.
  // @ts-ignore: wider than the index signature of an array.
  interface Argv extends Array<string> {
    [index: number]: string | undefined;
    slice(start?: number, end?: number): Argv;
  }
  interface Process {
    argv: Argv;
    exitCode: number | undefined;
    exit(code?: any): never;
    stdout: Output;
    stderr: Output;
    [other: string]: any;
  }
  interface Output {
    write(...text: any): boolean;
    [other: string]: any;
  }
  type Utf8 = "utf8" | "utf-8" | "UTF8" | "UTF-8";
}

declare module "node:process" {
  const process: RustportNode.Process;
  export default process;
  export const argv: RustportNode.Argv;
  export function exit(code?: any): never;
}

declare module "process" {
  export * from "node:process";
  export { default } from "node:process";
}

declare module "node:fs" {
  export function readFileSync(path: any, options: RustportNode.Utf8 | { encoding: RustportNode.Utf8; flag?: any }): string;
  export function readFileSync(path: any, options?: any): any;
  export function writeFileSync(path: any, text: any, options?: any): void;
  export function appendFileSync(path: any, text: any, options?: any): void;
  export function existsSync(path: any): boolean;
  export const promises: typeof import("node:fs/promises");
}

declare module "fs" {
  export * from "node:fs";
}

declare module "node:fs/promises" {
  export function readFile(path: any, options: RustportNode.Utf8 | { encoding: RustportNode.Utf8; flag?: any }): Promise<string>;
  export function readFile(path: any, options?: any): Promise<any>;
  export function writeFile(path: any, text: any, options?: any): Promise<void>;
  export function appendFile(path: any, text: any, options?: any): Promise<void>;
  export function mkdir(path: any, options?: any): Promise<any>;
}

declare module "fs/promises" {
  export * from "node:fs/promises";
}
