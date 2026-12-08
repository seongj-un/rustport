def mean(values):
    return sum(values) / len(values) if values else 0


def scale(values: list[float], by):
    return [v * by for v in values]
