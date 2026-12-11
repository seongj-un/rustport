"""A tiny web framework look-alike: routes, requests and JSON responses,
run in process from the command line (no network)."""

import json

REQUESTS_SERVED = 0


class SafeText(str):
    """Text the framework has marked safe to show as is (as web frameworks
    mark escaped HTML): a `str` subclass."""


class Request:
    def __init__(self, path: str, params: dict[str, str], body: str):
        self.path = path
        self.params = params
        self.body = body

    def param(self, name: str, default: str) -> str:
        return self.params.get(name, default)

    def safe_lines(self) -> list[str]:
        """The body's non-blank lines, each marked safe."""
        return [SafeText(line) for line in self.body.splitlines() if line.strip()]


class Response:
    def __init__(self, status: int, payload: dict):
        self.status = status
        self.payload = payload

    def text(self) -> str:
        return render_json(self.payload)


def render_json(payload: dict) -> str:
    return json.dumps(payload, ensure_ascii=False, indent=2)


class App:
    def __init__(self, name: str):
        self.name = name
        self.routes = {}

    def route(self, path: str):
        def register(handler):
            self.routes[path] = handler
            return handler

        return register

    def handle(self, request: Request) -> Response:
        global REQUESTS_SERVED
        REQUESTS_SERVED += 1
        handler = self.routes.get(request.path)
        if handler is None:
            return Response(404, {"error": f"no route {request.path}"})
        try:
            return handler(request)
        except ValueError as e:
            return Response(400, {"error": str(e)})


app = App("dupfind")
