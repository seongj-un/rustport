// The body of dupfind's `read_names`, for a selection that reaches into
// a second file, written by hand from
// `samples/python/dupfind/src/handlers.py` alone: what a model's answer
// to that module's fill request holds. `tests/partial_fill.rs` sends it
// as that answer; it is no recording of a model.

pub fn read_names(body: &str) -> Vec<String> {
    py::splitlines(body, false)
        .into_iter()
        .filter(|line| !py::strip(line, None).is_empty())
        .collect()
}
