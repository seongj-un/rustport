"""What can go wrong in the zoo."""


class ZooError(Exception):
    pass


class MissingError(ZooError):
    pass
