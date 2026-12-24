// Adds a todo to a new list or to the one in todos.json, and reads the file
// back. A todo is made in another order than `Todo` declares, and the file
// shows that order.

import { readFileSync, writeFileSync } from "node:fs";
import process from "node:process";

interface Todo {
  id: number;
  title: string;
  done: boolean;
}

function load(): Todo[] {
  return JSON.parse(readFileSync("todos.json", "utf8")) as Todo[];
}

function save(todos: Todo[]): void {
  writeFileSync("todos.json", JSON.stringify(todos, null, 2) + "\n");
}

function add(todos: Todo[], title: string): Todo[] {
  return [...todos, { title, done: false, id: todos.length + 1 }];
}

const start = process.argv[2] === "new" ? [] : load();
save(add(start, process.argv[3] ?? ""));
process.stdout.write(`${load().length} todos\n`);
