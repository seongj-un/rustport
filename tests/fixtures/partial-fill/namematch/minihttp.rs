// The bodies of namematch's `minihttp` module for a selection that
// chooses `text`, written by hand from
// `samples/ts/namematch/src/minihttp.ts` alone: what a model's answer to
// that module's fill request holds. `tests/partial_fill.rs` sends it as
// that answer; it is no recording of a model.

pub fn text(status: f64, body: &str) -> Response {
    Response {
        status,
        r#type: "text/plain".to_string(),
        body: body.to_string(),
    }
}

impl HttpError {
    pub fn new(status: f64, message: &str) -> Self {
        HttpError {
            name: "HttpError".to_string(),
            message: message.to_string(),
            status,
        }
    }
}
