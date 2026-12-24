// Reads two JSON files. Of package.json it prints two fields and never sees
// the other keys; todos.json it writes back, with every key it read.

import { readFileSync, writeFileSync } from "node:fs";
import process from "node:process";

interface Package {
  name: string;
  description?: string;
  repository: { url: string };
}

interface Todo {
  id: number;
  title: string;
  done: boolean;
}

function about(): string {
  const pkg = JSON.parse(readFileSync("package.json", "utf8")) as Package;
  return `${pkg.name} ${pkg.repository.url}\n`;
}

function finish(): string {
  const todos: Todo[] = JSON.parse(readFileSync("todos.json", "utf8"));
  for (const todo of todos) todo.done = true;
  writeFileSync("todos.json", JSON.stringify(todos, null, 2) + "\n");
  return `${todos.length} done\n`;
}

process.stdout.write(process.argv[2] === "about" ? about() : finish());
