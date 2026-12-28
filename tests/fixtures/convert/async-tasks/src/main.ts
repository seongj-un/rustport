import { readFile, writeFile } from "node:fs/promises";

interface Task {
  title: string;
  done: boolean;
}

async function load(path: string): Promise<Task[]> {
  const text = await readFile(path, "utf8").catch(() => "[]");
  return JSON.parse(text) as Task[];
}

async function save(path: string, tasks: Task[]): Promise<void> {
  await writeFile(path, JSON.stringify(tasks) + "\n");
}

async function finish(tasks: Task[], title: string): Promise<void> {
  const task = tasks.find((t) => t.title === title);
  if (task === undefined) throw new Error(`no task ${title}`);
  task.done = true;
}

async function main(command: string, title: string): Promise<void> {
  const tasks = await load("tasks.json");
  if (command === "add") tasks.push({ title, done: false });
  else if (command === "done") await finish(tasks, title);
  else throw new Error(`unknown command ${command}`);
  await save("tasks.json", tasks);
  for (const task of tasks) console.log(`${task.done ? "x" : "-"} ${task.title}`);
}

main(process.argv[2] ?? "", process.argv[3] ?? "").catch((error: Error) => {
  console.error(`error: ${error.message}`);
  process.exitCode = 1;
});
