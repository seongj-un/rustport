import json
from dataclasses import asdict

from include import Config, include


def main() -> None:
    config = Config(True)
    print(include(config, "a"), include(config, "b"), config.macro("x"))
    print(json.dumps(asdict(config)))


if __name__ == "__main__":
    main()
