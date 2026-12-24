import { readFileSync } from "node:fs";

import { dayOf } from "./dates.ts";

export type Game = [Date, string, string, number, number];

/** A reader whose child says what a row is. */
export abstract class CsvReader<T> {
  rows: T[] = [];
  file: string;

  constructor(file: string) {
    this.file = file;
  }

  abstract toRow(cells: string[]): T;

  load(): void {
    this.rows = readFileSync(this.file, "utf8")
      .trim()
      .split("\n")
      .map((line: string): string[] => line.split(","))
      .map(this.toRow);
  }
}

export class GameReader extends CsvReader<Game> {
  toRow(cells: string[]): Game {
    return [dayOf(cells[0]!), cells[1]!, cells[2]!, Number(cells[3]), Number(cells[4])];
  }
}
