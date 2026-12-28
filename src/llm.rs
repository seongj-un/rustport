//! The LLM backend interface the converter uses to fill function bodies
//! (stage 1 onward).
//!
//! - [`ReplayBackend`] answers from recorded responses, looked up by a hash of
//!   the request. Tests and CI use only this backend.
//! - [`ClaudeCliBackend`] runs the official `claude` CLI in print mode on this
//!   server's Claude subscription. It never reads Claude Code's credentials;
//!   it only starts the binary.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::exec::{self, Env, RunError, Spec, Stdin};
use crate::fsutil;
use crate::text::{escape_controls, show_path};

/// One request to a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmRequest {
    /// System prompt; empty means the backend's default.
    pub system: String,
    pub prompt: String,
    /// Model name or alias as the backend understands it (`sonnet`, `haiku`, a full id).
    pub model: String,
}

/// Token counts, when the backend reports them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmUsage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_creation_input_tokens: u64,
    #[serde(default)]
    pub cache_read_input_tokens: u64,
}

/// The model's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmResponse {
    pub text: String,
    pub usage: Option<LlmUsage>,
}

/// Why a request got no answer.
#[derive(Debug)]
pub enum LlmError {
    /// No recording for this request. `detail` says where the request was
    /// kept (`<key>.missed.json`) and how it differs from the most similar
    /// recording.
    ReplayMissing {
        key: String,
        path: PathBuf,
        detail: String,
    },
    /// The recording exists but cannot be used.
    ReplayInvalid {
        path: PathBuf,
        reason: String,
    },
    /// `claude` could not be started or its run failed before it answered.
    Spawn(String),
    Timeout(Duration),
    /// `claude` exited with an error and printed no result object.
    Exit {
        status: String,
        stderr: String,
    },
    /// The output was not the expected JSON.
    BadOutput(String),
    /// `claude` printed a result object marked as an error.
    Reported {
        subtype: String,
        message: String,
    },
    /// `claude` is logged in some other way than the subscription (an API key
    /// would bill the API); nothing was sent.
    NotSubscription(String),
}

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LlmError::ReplayMissing { key, path, detail } => {
                write!(f, "녹화된 응답이 없습니다: {} (키 {key})", show_path(path))?;
                if !detail.is_empty() {
                    write!(f, "\n{detail}")?;
                }
                Ok(())
            }
            LlmError::ReplayInvalid { path, reason } => write!(
                f,
                "녹화된 응답 파일을 쓸 수 없습니다: {}: {}",
                show_path(path),
                escape_controls(reason)
            ),
            LlmError::Spawn(message) => write!(f, "claude를 실행하지 못했습니다: {message}"),
            LlmError::Timeout(limit) => {
                write!(f, "claude 응답 시간 초과(제한 {}초)", limit.as_secs_f64())
            }
            LlmError::Exit { status, stderr } => {
                write!(f, "claude가 종료 코드 {status}로 끝났습니다: {stderr}")
            }
            LlmError::BadOutput(message) => {
                write!(f, "claude 출력을 읽지 못했습니다: {message}")
            }
            LlmError::Reported { subtype, message } => {
                write!(f, "claude가 오류를 알렸습니다({subtype}): {message}")
            }
            LlmError::NotSubscription(method) => write!(
                f,
                "claude가 구독 로그인이 아닌 방식으로 인증돼 있어 호출하지 않았습니다(authMethod: {method})"
            ),
        }
    }
}

impl std::error::Error for LlmError {}

/// A model the converter can ask.
pub trait LlmBackend {
    /// Sends one request. Implementations do not retry on their own; callers
    /// decide whether a failure is worth another call.
    fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError>;
}

/// Largest recording read (16 MiB).
const REPLAY_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Prefix of the hashed bytes; a new key scheme gets a new version here.
const REPLAY_KEY_DOMAIN: &[u8] = b"rustport-replay-v1\n";

/// Answers from files `<dir>/<key>.json`, `<key>` being [`ReplayBackend::key`]
/// of the request. A file holds `{"text": ..., "usage": {...} | null}` and may
/// carry the request (`"request": {model, system, prompt}`) for people reading
/// it; when present it must match.
///
/// The same request can come again in one run (a fix the checks refused
/// leaves the crate, and so the next prompt, as it was) and get another
/// answer. The n-th time from n = 2 is `<key>-<n>.json`: recording saves
/// every time, writes `"seq": n` in the file, and replay answers in the
/// same order. A replay that asks a numbered request more often than it was
/// recorded has gone another way than the recording did and stops with
/// [`LlmError::ReplayMissing`]. Files without `seq` were recorded before the
/// numbering, when the same request was saved once: such a request is
/// answered by its last file however often it is asked.
#[derive(Debug)]
pub struct ReplayBackend {
    dir: PathBuf,
    /// How often each key was asked (replay) or saved (recording) so far.
    seen: Mutex<BTreeMap<String, u32>>,
}

#[derive(Serialize, Deserialize)]
struct ReplayFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    request: Option<ReplayRequest>,
    /// Which time of the same request this file answers (1, 2, ...);
    /// missing in recordings made before the numbering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seq: Option<u32>,
    text: String,
    #[serde(default)]
    usage: Option<LlmUsage>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct ReplayRequest {
    model: String,
    system: String,
    prompt: String,
}

impl ReplayRequest {
    fn of(request: &LlmRequest) -> Self {
        Self {
            model: request.model.clone(),
            system: request.system.clone(),
            prompt: request.prompt.clone(),
        }
    }
}

impl ReplayBackend {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            seen: Mutex::new(BTreeMap::new()),
        }
    }

    /// The folder of the recordings.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Counts one more use of `key` and returns the count (1 the first time).
    fn next_count(&self, key: &str) -> u32 {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let count = seen.entry(key.to_string()).or_insert(0);
        *count += 1;
        *count
    }

    /// The file of the `n`-th recording of `key`: `<key>.json`, then
    /// `<key>-2.json`, ...
    fn nth_path(&self, key: &str, n: u32) -> PathBuf {
        if n <= 1 {
            self.dir.join(format!("{key}.json"))
        } else {
            self.dir.join(format!("{key}-{n}.json"))
        }
    }

    /// Lowercase hex SHA-256 over the model, the system prompt and the prompt,
    /// each prefixed with its length so that moving text from one part to the
    /// next always changes the key.
    pub fn key(request: &LlmRequest) -> String {
        let mut hasher = Sha256::new();
        hasher.update(REPLAY_KEY_DOMAIN);
        for part in [&request.model, &request.system, &request.prompt] {
            hasher.update((part.len() as u64).to_be_bytes());
            hasher.update(part.as_bytes());
        }
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// Where the first recording of `request` lives.
    pub fn path_for(&self, request: &LlmRequest) -> PathBuf {
        self.nth_path(&Self::key(request), 1)
    }

    /// For a request without a recording: keeps the request as
    /// `<key>.missed.json` next to the recordings, and finds the recording
    /// whose prompt stays the same the longest (the same purpose and
    /// module, normally) and the first line where they part.
    ///
    /// The folder may come from someone else, and the name is known from
    /// the request: the file is put there as a new one, never written
    /// through a link under that name (issue #191).
    fn explain_miss(&self, request: &LlmRequest) -> String {
        let mut out = Vec::new();
        let missed = self.dir.join(format!("{}.missed.json", Self::key(request)));
        let body = serde_json::to_vec_pretty(&ReplayRequest::of(request)).unwrap_or_default();
        match fsutil::replace_file(&missed, &body) {
            Ok(()) => out.push(format!("  요청을 남겼습니다: {}", show_path(&missed))),
            Err(e) => out.push(format!("  요청을 남기지 못했습니다: {e}")),
        }
        let first_difference = |a: &str, b: &str| -> Option<(usize, String, String)> {
            let (mut x, mut y) = (a.lines(), b.lines());
            for n in 1.. {
                match (x.next(), y.next()) {
                    (None, None) => return None,
                    (l, r) if l != r => {
                        return Some((
                            n,
                            l.unwrap_or("(끝)").to_string(),
                            r.unwrap_or("(끝)").to_string(),
                        ));
                    }
                    _ => {}
                }
            }
            None
        };
        let mut best: Option<(usize, PathBuf, &'static str, String, String)> = None;
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !name.ends_with(".json") || name.ends_with(".missed.json") {
                continue;
            }
            let Ok(bytes) = fsutil::read_capped(&path, REPLAY_MAX_BYTES) else {
                continue;
            };
            let Ok(ReplayFile {
                request: Some(stored),
                ..
            }) = serde_json::from_slice::<ReplayFile>(&bytes)
            else {
                continue;
            };
            let (part, difference) = if stored.model != request.model {
                (
                    "모델",
                    Some((1, stored.model.clone(), request.model.clone())),
                )
            } else if stored.system != request.system {
                (
                    "시스템 프롬프트",
                    first_difference(&stored.system, &request.system),
                )
            } else {
                (
                    "프롬프트",
                    first_difference(&stored.prompt, &request.prompt),
                )
            };
            let Some((line, recorded, asked)) = difference else {
                continue;
            };
            // The system prompt comes before the prompt: a difference there
            // is earlier than any in the prompt.
            let rank = if part == "프롬프트" {
                line + 1_000_000
            } else {
                line
            };
            if best.as_ref().is_none_or(|b| rank > b.0) {
                best = Some((rank, path.clone(), part, recorded, asked));
            }
        }
        match best {
            Some((rank, path, part, recorded, asked)) => {
                let line = if part == "프롬프트" {
                    rank - 1_000_000
                } else {
                    rank
                };
                let cut = |s: &str| escape_controls(&s.chars().take(200).collect::<String>());
                out.push(format!(
                    "  가장 비슷한 녹화: {}\n  {part} {line}번째 줄부터 다릅니다.\n    녹화: {}\n    요청: {}",
                    show_path(&path),
                    cut(&recorded),
                    cut(&asked)
                ));
            }
            None => out.push("  비교할 녹화가 없습니다".to_string()),
        }
        out.join("\n")
    }

    /// Stores a response for `request` (for recording runs): the n-th save
    /// of the same request goes to the n-th file. Never overwrites an
    /// existing recording.
    pub fn save(&self, request: &LlmRequest, response: &LlmResponse) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.dir)?;
        let key = Self::key(request);
        let n = self.next_count(&key);
        let path = self.nth_path(&key, n);
        let file = ReplayFile {
            request: Some(ReplayRequest::of(request)),
            seq: Some(n),
            text: response.text.clone(),
            usage: response.usage,
        };
        let mut body = serde_json::to_vec_pretty(&file).map_err(io::Error::other)?;
        body.push(b'\n');
        fs::File::options()
            .write(true)
            .create_new(true)
            .open(&path)?
            .write_all(&body)?;
        Ok(path)
    }
}

impl LlmBackend for ReplayBackend {
    fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        let key = Self::key(request);
        let n = self.next_count(&key);
        // The n-th recording, or the last one when fewer were recorded
        // (allowed only for files from before the numbering, below).
        let mut found = None;
        for m in (1..=n).rev() {
            let path = self.nth_path(&key, m);
            match fsutil::read_capped(&path, REPLAY_MAX_BYTES) {
                Ok(bytes) => {
                    found = Some((m, path, bytes));
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(LlmError::ReplayInvalid {
                        path,
                        reason: e.to_string(),
                    });
                }
            }
        }
        let Some((m, path, bytes)) = found else {
            return Err(LlmError::ReplayMissing {
                detail: self.explain_miss(request),
                path: self.nth_path(&key, 1),
                key,
            });
        };
        let file: ReplayFile = match serde_json::from_slice(&bytes) {
            Ok(file) => file,
            Err(e) => {
                return Err(LlmError::ReplayInvalid {
                    path,
                    reason: e.to_string(),
                });
            }
        };
        match file.seq {
            Some(seq) if seq != m => {
                return Err(LlmError::ReplayInvalid {
                    path,
                    reason: format!("파일의 순번(seq {seq})이 파일 이름의 순번({m})과 다릅니다"),
                });
            }
            Some(_) if m < n => {
                return Err(LlmError::ReplayMissing {
                    detail: format!(
                        "  같은 요청이 녹화에는 {m}번 있는데 {n}번째로 물었습니다(마지막 녹화: {}). 재생이 녹화 때와 다른 길로 갔습니다.",
                        show_path(&path)
                    ),
                    path: self.nth_path(&key, n),
                    key,
                });
            }
            _ => {}
        }
        if file
            .request
            .as_ref()
            .is_some_and(|stored| *stored != ReplayRequest::of(request))
        {
            return Err(LlmError::ReplayInvalid {
                path,
                reason: "파일에 적힌 요청이 이 요청과 다릅니다".to_string(),
            });
        }
        Ok(LlmResponse {
            text: file.text,
            usage: file.usage,
        })
    }
}

/// Variables removed from the `claude` child's environment: each one would
/// switch Claude Code from the subscription login to API-key billing, another
/// provider or another endpoint.
pub const CLAUDE_ENV_REMOVE: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_PROFILE",
    "ANTHROPIC_FEDERATION_RULE_ID",
    "ANTHROPIC_FEDERATION_ORGANIZATION_ID",
];
/// Prefixes removed for the same reason (`CLAUDE_CODE_USE_BEDROCK`, `_VERTEX` ...).
pub const CLAUDE_ENV_REMOVE_PREFIXES: &[&str] = &["CLAUDE_CODE_USE_"];
/// `authMethod` values of `claude auth status --json` that mean the subscription login.
const SUBSCRIPTION_AUTH_METHODS: &[&str] = &["claude.ai", "oauth_token"];
/// Largest stdout/stderr kept from `claude`.
const CLAUDE_OUTPUT_CAP: usize = 16 * 1024 * 1024;
const AUTH_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(600);
/// Characters of an error text kept in an [`LlmError`].
const ERROR_TEXT_CHARS: usize = 300;

/// Runs `claude -p --output-format json --tools "" --no-session-persistence
/// --strict-mcp-config --model <model> [--system-prompt <system>]` with the
/// prompt on stdin, without a shell, from an empty temporary folder. Before the
/// first request it checks `claude auth status --json` and refuses anything
/// but the subscription login.
#[derive(Debug)]
pub struct ClaudeCliBackend {
    command: Vec<OsString>,
    timeout: Duration,
    subscription_checked: OnceLock<()>,
}

impl Default for ClaudeCliBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl ClaudeCliBackend {
    pub fn new() -> Self {
        Self {
            command: vec!["claude".into()],
            timeout: DEFAULT_TIMEOUT,
            subscription_checked: OnceLock::new(),
        }
    }

    /// Runs another command instead of `claude` (a fake in tests). The words
    /// come before rustport's own arguments. Must not be empty.
    pub fn with_command(mut self, command: Vec<OsString>) -> Self {
        assert!(!command.is_empty(), "the claude command needs a program");
        self.command = command;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The arguments after the program for one request. The prompt is not
    /// among them: it goes on stdin (no argument size limit, and a prompt
    /// starting with `-` cannot be read as an option).
    pub fn print_args(&self, request: &LlmRequest) -> Vec<OsString> {
        let mut args: Vec<OsString> = [
            "-p",
            "--output-format",
            "json",
            "--tools",
            "",
            "--no-session-persistence",
            "--strict-mcp-config",
            "--model",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        args.push(request.model.clone().into());
        if !request.system.is_empty() {
            args.push("--system-prompt".into());
            args.push(request.system.clone().into());
        }
        args
    }

    fn spec(&self, args: Vec<OsString>, cwd: &Path, stdin: Stdin, timeout: Duration) -> Spec {
        let mut argv = self.command.clone();
        argv.extend(args);
        Spec {
            argv,
            cwd: cwd.to_path_buf(),
            env: Env::Inherit {
                remove: CLAUDE_ENV_REMOVE.to_vec(),
                remove_prefixes: CLAUDE_ENV_REMOVE_PREFIXES.to_vec(),
            },
            stdin,
            timeout,
            output_cap: CLAUDE_OUTPUT_CAP,
            // claude needs its own login, settings and the network; it runs
            // with every tool off (`--tools ""`) instead.
            limits: None,
            confine: None,
        }
    }

    /// Checks that `claude` is logged in with the subscription.
    pub fn check_subscription(&self, cwd: &Path) -> Result<(), LlmError> {
        let args = ["auth", "status", "--json"].map(OsString::from).to_vec();
        let output =
            exec::run(&self.spec(args, cwd, Stdin::Null, AUTH_TIMEOUT)).map_err(run_error)?;
        if !output.status.success() {
            return Err(LlmError::Exit {
                status: exec::describe_status(&output.status),
                stderr: short_bytes(&output.stderr),
            });
        }
        #[derive(Deserialize)]
        struct AuthStatus {
            #[serde(rename = "authMethod")]
            auth_method: Option<String>,
        }
        let status: AuthStatus = serde_json::from_slice(&output.stdout)
            .map_err(|e| LlmError::BadOutput(format!("auth status: {e}")))?;
        let method = status.auth_method.unwrap_or_default();
        if SUBSCRIPTION_AUTH_METHODS.contains(&method.as_str()) {
            Ok(())
        } else {
            Err(LlmError::NotSubscription(escape_controls(&method)))
        }
    }
}

impl LlmBackend for ClaudeCliBackend {
    fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        // An empty working folder under rustport's private temp base: no
        // project's CLAUDE.md or settings apply, and no folder another account
        // can write lies on the way up (Claude Code reads CLAUDE.md from every
        // parent folder). The user's own ~/.claude settings still apply.
        let cwd = crate::fsutil::temp_dir("rustport-claude-")
            .map_err(|e| LlmError::Spawn(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
        if self.subscription_checked.get().is_none() {
            self.check_subscription(cwd.path())?;
            let _ = self.subscription_checked.set(());
        }
        let spec = self.spec(
            self.print_args(request),
            cwd.path(),
            Stdin::Bytes(request.prompt.clone().into_bytes()),
            self.timeout,
        );
        let output = exec::run(&spec).map_err(run_error)?;
        parse_print_output(&output.stdout, &output.stderr, &output.status)
    }
}

fn run_error(err: RunError) -> LlmError {
    match err {
        RunError::Timeout(limit) => LlmError::Timeout(limit),
        other => LlmError::Spawn(other.to_string()),
    }
}

#[derive(Deserialize)]
struct PrintResult {
    #[serde(default)]
    subtype: Option<String>,
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    result: Option<String>,
    #[serde(default)]
    usage: Option<LlmUsage>,
}

/// Reads the output of `claude -p --output-format json`: one result object.
pub fn parse_print_output(
    stdout: &[u8],
    stderr: &[u8],
    status: &ExitStatus,
) -> Result<LlmResponse, LlmError> {
    match serde_json::from_slice::<PrintResult>(stdout) {
        Ok(result) if result.is_error || !status.success() => Err(LlmError::Reported {
            subtype: escape_controls(result.subtype.as_deref().unwrap_or("unknown")),
            message: short_text(result.result.as_deref().unwrap_or("")),
        }),
        Ok(result) => match result.result {
            Some(text) => Ok(LlmResponse {
                text,
                usage: result.usage,
            }),
            None => Err(LlmError::BadOutput("result 값이 없습니다".to_string())),
        },
        Err(_) if !status.success() => Err(LlmError::Exit {
            status: exec::describe_status(status),
            stderr: short_bytes(stderr),
        }),
        Err(e) => Err(LlmError::BadOutput(e.to_string())),
    }
}

fn short_bytes(bytes: &[u8]) -> String {
    short_text(&String::from_utf8_lossy(bytes))
}

fn short_text(text: &str) -> String {
    escape_controls(text.trim())
        .chars()
        .take(ERROR_TEXT_CHARS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    fn request(system: &str, prompt: &str) -> LlmRequest {
        LlmRequest {
            system: system.into(),
            prompt: prompt.into(),
            model: "haiku".into(),
        }
    }

    fn exit(code: i32) -> ExitStatus {
        ExitStatus::from_raw(code << 8)
    }

    #[test]
    fn replay_key_is_stable_and_separates_parts() {
        let key = ReplayBackend::key(&request("sys", "hi"));
        assert_eq!(key.len(), 64);
        assert!(
            key.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_eq!(key, ReplayBackend::key(&request("sys", "hi")));
        assert_ne!(key, ReplayBackend::key(&request("sy", "shi")));
        assert_ne!(key, ReplayBackend::key(&request("sys", "hi ")));
        let mut other_model = request("sys", "hi");
        other_model.model = "sonnet".into();
        assert_ne!(key, ReplayBackend::key(&other_model));
    }

    #[test]
    fn replay_answers_saved_requests_and_refuses_others() {
        let dir = tempfile::tempdir().unwrap();
        let backend = ReplayBackend::new(dir.path());
        let req = request("convert", "fn add");
        let response = LlmResponse {
            text: "fn add(a: i32, b: i32) -> i32 { a + b }".into(),
            usage: Some(LlmUsage {
                input_tokens: 10,
                output_tokens: 5,
                ..LlmUsage::default()
            }),
        };
        let path = backend.save(&req, &response).unwrap();
        assert_eq!(path, backend.path_for(&req));
        // Replay counts on its own backend, as a replay run does.
        assert_eq!(
            ReplayBackend::new(dir.path()).complete(&req).unwrap(),
            response
        );
        // A new backend on the same folder counts from 1 again: the first
        // file exists and is not overwritten.
        assert!(
            ReplayBackend::new(dir.path())
                .save(&req, &response)
                .is_err(),
            "save must not overwrite"
        );

        let missing = backend.complete(&request("convert", "fn sub")).unwrap_err();
        assert!(
            matches!(missing, LlmError::ReplayMissing { .. }),
            "{missing}"
        );
        let text = missing.to_string();
        assert!(text.contains("녹화된 응답이 없습니다"), "{text}");
        // The missed request is kept, and the closest recording is named
        // with the first line that differs.
        assert!(text.contains(".missed.json"), "{text}");
        assert!(text.contains("가장 비슷한 녹화"), "{text}");
        assert!(text.contains("줄부터 다릅니다"), "{text}");
        assert!(text.contains("fn sub"), "{text}");
        let missed: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".missed.json"))
            .collect();
        assert_eq!(missed.len(), 1);
        let kept = fs::read_to_string(missed[0].path()).unwrap();
        assert!(kept.contains("fn sub"), "{kept}");

        // Issue #206: both lines hold the source, and the recorded one may
        // come from someone else.
        let turned = backend
            .complete(&request("convert", "fn \u{202e}add\u{1b}[2J"))
            .unwrap_err()
            .to_string();
        assert!(
            turned.ends_with("요청: fn \\u{202e}add\\u{1b}[2J"),
            "{turned:?}"
        );
    }

    /// Issue #191: a `<key>.missed.json` that was a link was written
    /// through, so a replay folder from someone else could overwrite a file
    /// of the user's with the request. The request is kept as a new file of
    /// the folder.
    #[test]
    fn a_missed_request_is_written_through_no_link() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("replay");
        fs::create_dir(&folder).unwrap();
        let victim = dir.path().join("victim");
        fs::write(&victim, "KEEP").unwrap();
        let req = request("convert", "fn sub");
        let missed = folder.join(format!("{}.missed.json", ReplayBackend::key(&req)));
        std::os::unix::fs::symlink(&victim, &missed).unwrap();

        let err = ReplayBackend::new(&folder).complete(&req).unwrap_err();
        assert!(matches!(err, LlmError::ReplayMissing { .. }), "{err}");
        assert_eq!(fs::read_to_string(&victim).unwrap(), "KEEP");
        // The request is kept all the same, as a file of the folder.
        assert!(err.to_string().contains("요청을 남겼습니다"), "{err}");
        assert!(fs::symlink_metadata(&missed).unwrap().is_file());
        let kept = fs::read_to_string(&missed).unwrap();
        assert!(kept.contains("fn sub"), "{kept}");

        // A link to a file that does not exist makes none there either.
        let other = request("convert", "fn mul");
        let nowhere = dir.path().join("nowhere");
        let missed = folder.join(format!("{}.missed.json", ReplayBackend::key(&other)));
        std::os::unix::fs::symlink(&nowhere, &missed).unwrap();
        let err = ReplayBackend::new(&folder).complete(&other).unwrap_err();
        assert!(matches!(err, LlmError::ReplayMissing { .. }), "{err}");
        assert!(fs::symlink_metadata(&nowhere).is_err());
        assert!(fs::symlink_metadata(&missed).unwrap().is_file());
        // Only the two requests are in the folder: no file is left from
        // the writing.
        let names: Vec<String> = fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(
            names.iter().all(|n| n.ends_with(".missed.json")),
            "{names:?}"
        );
    }

    #[test]
    fn a_repeated_request_is_recorded_and_replayed_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let req = request("convert", "fn add");
        let answer = |text: &str| LlmResponse {
            text: text.into(),
            usage: None,
        };
        let recorder = ReplayBackend::new(dir.path());
        let first = recorder.save(&req, &answer("one")).unwrap();
        let second = recorder.save(&req, &answer("two")).unwrap();
        // The first keeps the plain key, so older recordings still match.
        assert_eq!(first, recorder.path_for(&req));
        let key = ReplayBackend::key(&req);
        assert_eq!(second, dir.path().join(format!("{key}-2.json")));
        // Another request has its own count.
        let other = request("convert", "fn sub");
        assert_eq!(
            recorder.save(&other, &answer("sub")).unwrap(),
            recorder.path_for(&other)
        );

        // Every file says which time it answers.
        for (path, seq) in [(&first, 1), (&second, 2)] {
            let file: ReplayFile = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            assert_eq!(file.seq, Some(seq), "{}", path.display());
        }

        let replay = ReplayBackend::new(dir.path());
        assert_eq!(replay.complete(&req).unwrap().text, "one");
        assert_eq!(replay.complete(&other).unwrap().text, "sub");
        assert_eq!(replay.complete(&req).unwrap().text, "two");
        // Asked more often than recorded: the replay went another way than
        // the recording, so it stops instead of answering again.
        let Err(LlmError::ReplayMissing { path, detail, .. }) = replay.complete(&req) else {
            panic!("a third answer");
        };
        assert_eq!(path, dir.path().join(format!("{key}-3.json")));
        assert!(detail.contains("녹화에는 2번 있는데 3번째로"), "{detail}");
        assert!(matches!(
            replay.complete(&other),
            Err(LlmError::ReplayMissing { .. })
        ));

        // A file numbered wrong is refused.
        fs::write(
            &second,
            fs::read_to_string(&second)
                .unwrap()
                .replace("\"seq\": 2", "\"seq\": 1"),
        )
        .unwrap();
        let replay = ReplayBackend::new(dir.path());
        replay.complete(&req).unwrap();
        assert!(matches!(
            replay.complete(&req),
            Err(LlmError::ReplayInvalid { .. })
        ));
    }

    #[test]
    fn a_recording_from_before_the_numbering_answers_every_time() {
        let dir = tempfile::tempdir().unwrap();
        let backend = ReplayBackend::new(dir.path());
        let req = request("convert", "fn add");
        let stored = r#"{"request": {"model": "haiku", "system": "convert", "prompt": "fn add"}, "text": "old"}"#;
        fs::write(backend.path_for(&req), stored).unwrap();
        for _ in 0..3 {
            assert_eq!(backend.complete(&req).unwrap().text, "old");
        }
    }

    #[test]
    fn replay_reads_minimal_files_and_checks_stored_requests() {
        let dir = tempfile::tempdir().unwrap();
        let backend = ReplayBackend::new(dir.path());
        let req = request("", "p");
        fs::write(backend.path_for(&req), r#"{"text": "ok"}"#).unwrap();
        assert_eq!(
            backend.complete(&req).unwrap(),
            LlmResponse {
                text: "ok".into(),
                usage: None
            }
        );

        let other = request("", "q");
        fs::write(
            backend.path_for(&other),
            r#"{"request": {"model": "haiku", "system": "", "prompt": "not q"}, "text": "x"}"#,
        )
        .unwrap();
        assert!(matches!(
            backend.complete(&other),
            Err(LlmError::ReplayInvalid { .. })
        ));

        let broken = request("", "r");
        fs::write(backend.path_for(&broken), "not json").unwrap();
        assert!(matches!(
            backend.complete(&broken),
            Err(LlmError::ReplayInvalid { .. })
        ));
    }

    #[test]
    fn print_args_follow_the_documented_command() {
        let backend = ClaudeCliBackend::new();
        let args: Vec<String> = backend
            .print_args(&request("be brief", "-not an option"))
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect();
        assert_eq!(
            args,
            [
                "-p",
                "--output-format",
                "json",
                "--tools",
                "",
                "--no-session-persistence",
                "--strict-mcp-config",
                "--model",
                "haiku",
                "--system-prompt",
                "be brief"
            ]
        );
        let no_system = backend.print_args(&request("", "x"));
        assert!(!no_system.iter().any(|a| a == "--system-prompt"));
    }

    #[test]
    fn claude_child_loses_billing_variables() {
        for name in [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
        ] {
            assert!(CLAUDE_ENV_REMOVE.contains(&name), "{name}");
        }
        assert!(CLAUDE_ENV_REMOVE_PREFIXES.contains(&"CLAUDE_CODE_USE_"));
        let spec = ClaudeCliBackend::new().spec(vec![], Path::new("/"), Stdin::Null, AUTH_TIMEOUT);
        match spec.env {
            Env::Inherit {
                remove,
                remove_prefixes,
            } => {
                assert_eq!(remove, CLAUDE_ENV_REMOVE);
                assert_eq!(remove_prefixes, CLAUDE_ENV_REMOVE_PREFIXES);
            }
            Env::Clean(_) => panic!("claude needs its own login environment"),
        }
    }

    #[test]
    fn parse_print_output_cases() {
        let ok = br#"{"type":"result","subtype":"success","is_error":false,"result":"OK","usage":{"input_tokens":3,"output_tokens":1,"cache_read_input_tokens":2,"service_tier":"standard"}}"#;
        let response = parse_print_output(ok, b"", &exit(0)).unwrap();
        assert_eq!(response.text, "OK");
        assert_eq!(
            response.usage,
            Some(LlmUsage {
                input_tokens: 3,
                output_tokens: 1,
                cache_creation_input_tokens: 0,
                cache_read_input_tokens: 2
            })
        );

        let reported = br#"{"type":"result","subtype":"error_during_execution","is_error":true,"result":"limit\nreached"}"#;
        match parse_print_output(reported, b"", &exit(1)) {
            Err(LlmError::Reported { subtype, message }) => {
                assert_eq!(subtype, "error_during_execution");
                assert_eq!(message, "limit\\nreached");
            }
            other => panic!("{other:?}"),
        }

        match parse_print_output(b"", b"boom\n", &exit(3)) {
            Err(LlmError::Exit { status, stderr }) => {
                assert_eq!(status, "3");
                assert_eq!(stderr, "boom");
            }
            other => panic!("{other:?}"),
        }

        assert!(matches!(
            parse_print_output(b"not json", b"", &exit(0)),
            Err(LlmError::BadOutput(_))
        ));
        assert!(matches!(
            parse_print_output(br#"{"is_error":false}"#, b"", &exit(0)),
            Err(LlmError::BadOutput(_))
        ));
    }

    /// A stand-in for `claude`, run through `/bin/sh` so the test never
    /// executes a file it just wrote. It answers `auth status` with
    /// `auth_method`, records its arguments and stdin, then runs `body`.
    fn fake(dir: &Path, auth_method: &str, body: &str) -> ClaudeCliBackend {
        let script = dir.join("fake-claude.sh");
        let log = dir.join("calls.log");
        let text = format!(
            "if [ \"$1\" = auth ]; then printf '{{\"loggedIn\":true,\"authMethod\":\"{auth_method}\"}}\\n'; exit 0; fi\n\
             for a in \"$@\"; do printf '[%s]' \"$a\"; done >> '{log}'\n\
             printf '\\n' >> '{log}'\n\
             prompt=$(cat)\n\
             {body}\n",
            log = log.display()
        );
        fs::write(&script, text).unwrap();
        ClaudeCliBackend::new()
            .with_command(vec!["/bin/sh".into(), script.into()])
            .with_timeout(Duration::from_secs(10))
    }

    #[test]
    fn claude_backend_sends_prompt_on_stdin_and_reads_the_result() {
        let dir = tempfile::tempdir().unwrap();
        let backend = fake(
            dir.path(),
            "claude.ai",
            r#"printf '{"type":"result","subtype":"success","is_error":false,"result":"got %s","usage":{"input_tokens":7,"output_tokens":2}}\n' "$prompt""#,
        );
        let response = backend
            .complete(&request("sys", "Reply with exactly: OK"))
            .unwrap();
        assert_eq!(response.text, "got Reply with exactly: OK");
        assert_eq!(response.usage.unwrap().input_tokens, 7);
        backend.complete(&request("sys", "again")).unwrap();
        let calls = fs::read_to_string(dir.path().join("calls.log")).unwrap();
        assert_eq!(
            calls.lines().collect::<Vec<_>>(),
            ["[-p][--output-format][json][--tools][][--no-session-persistence][--strict-mcp-config][--model][haiku][--system-prompt][sys]";
                2]
        );
    }

    #[test]
    fn claude_backend_refuses_non_subscription_logins_before_sending() {
        let dir = tempfile::tempdir().unwrap();
        let backend = fake(dir.path(), "api_key", "echo '{\"result\":\"x\"}'");
        let err = backend.complete(&request("", "hello")).unwrap_err();
        assert!(
            matches!(&err, LlmError::NotSubscription(method) if method == "api_key"),
            "{err}"
        );
        assert!(!dir.path().join("calls.log").exists(), "a request was sent");
    }

    #[test]
    fn claude_backend_reports_exit_codes_and_timeouts() {
        let dir = tempfile::tempdir().unwrap();
        let failing = fake(dir.path(), "claude.ai", "echo 'not logged in' >&2; exit 4");
        match failing.complete(&request("", "x")) {
            Err(LlmError::Exit { status, stderr }) => {
                assert_eq!(status, "4");
                assert_eq!(stderr, "not logged in");
            }
            other => panic!("{other:?}"),
        }

        let slow_dir = tempfile::tempdir().unwrap();
        let slow = fake(slow_dir.path(), "oauth_token", "sleep 5")
            .with_timeout(Duration::from_millis(300));
        let err = slow.complete(&request("", "x")).unwrap_err();
        assert!(matches!(err, LlmError::Timeout(_)), "{err}");
    }
}
