import datetime
import numpy as np
from os.path import *

from helpers import trace


class Meta(type):
    pass


class Plugin(metaclass=Meta):
    class Inner:
        pass


class Both(dict, list):
    pass


@trace
def traced(x: int) -> int:
    return eval("x + 1")


async def fetch() -> int:
    return 1


a, b = 1, 2
