"""`Team` has a field without a type the rules know and is left to the model;
`Player` names it, so it is too (E0425 before, issue #150)."""

from dataclasses import dataclass


class Team:
    def __init__(self, name: str, extra) -> None:
        self.name: str = name
        self.players: list["Player"] = []
        self.extra = extra


@dataclass
class Player:
    name: str
    team: "Team | None" = None


@dataclass
class Card:
    points: int


def show(p: Player, card: Card) -> str:
    return f"{p.name} {p.team.name if p.team else '-'} {card.points}"


if __name__ == "__main__":
    print(show(Player("a", Team("reds", 1)), Card(3)))
    print(show(Player("b"), Card(4)))
