// Issue #236: a date made in the local time zone, put into each row and
// never read. `node main.ts <csv file> <team>` counts the team's wins.

import { dayOf } from "./dates.ts";
import { GameReader, type Game } from "./reader.ts";

interface Analyzer {
  run(games: Game[]): string;
}

class Wins implements Analyzer {
  team: string;

  constructor(team: string) {
    this.team = team;
  }

  run(games: Game[]): string {
    let wins = 0;
    for (const game of games) {
      if (game[1] === this.team && game[3] > game[4]) wins++;
      else if (game[2] === this.team && game[4] > game[3]) wins++;
    }
    return `${this.team} won ${wins} of ${games.length} games`;
  }
}

interface Season {
  start: Date;
  name: string;
}

const season: Season = { start: dayOf("01/08/2023"), name: "2023/24" };

function report(analyzer: Analyzer, games: Game[]): void {
  console.log(`${season.name}: ${analyzer.run(games)}`);
}

const reader = new GameReader(process.argv[2] ?? "games.csv");
reader.load();
report(new Wins(process.argv[3] ?? "Leeds"), reader.rows);
