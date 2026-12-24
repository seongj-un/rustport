// `Team` holds a field the rules cannot move and is left to the model.
// `Player` names it, so it is too: written alone it named a type that is
// nowhere (E0425, issue #150). `Bad` had written the struct of `score`
// before it was refused; `Card` names neither and is written.

interface Team {
  players: Player[];
  budget: bigint;
}

interface Player {
  name: string;
  team: Team | null;
}

interface Bad {
  score: { points: number };
  total: bigint;
}

interface Card {
  score: { points: number };
}

function show(p: Player, card: Card): string {
  return `${p.name} ${p.team?.budget ?? "-"} ${card.score.points}`;
}

const team: Team = { players: [], budget: 12n };
const bad: Bad = { score: { points: 1 }, total: 2n };
console.log(show({ name: "a", team }, { score: { points: 3 } }), bad.total);
console.log(show({ name: "b", team: null }, { score: bad.score }));
