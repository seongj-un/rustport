import sys

from calc import mean, scale


def describe(values, unit):
    return f"{mean(values)} {unit}"


def read(path):
    with open(path, encoding="utf-8") as handle:
        return [float(line) for line in handle if line.strip()]


def main(argv):
    values = read(argv[0])
    print(describe(values, argv[1]))
    print(scale(values, 2))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
