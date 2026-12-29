//! `rustport compare <샘플> --partial <폴더>` (`docs/partial.md`): makes
//! the plan again from the sample and the folder's selection (it must be
//! the folder's plan), builds the core and bind crates confined, links a
//! new copy of the sample's source (the folder's `python/` is only for
//! people to read), puts the extension modules beside it and judges it
//! three ways, everything run through `exec::run` and Landlock as
//! `compare` runs a whole conversion:
//!
//! - the cases, compared with `expected/` (the original's record);
//! - each chosen function on the arguments the cases gave the original
//!   (recorded by `partial_hooks.py capture`), against what the original
//!   returned or raised;
//! - the time of each case and of each chosen function, original against
//!   partial, plus the calls that went back to the original function.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::commands::{self, Trust};
use crate::crate_check::{self, CoreRuntime, Origin};
use crate::error::Error;
use crate::exec::{self, Env};
use crate::frontend;
use crate::fsutil::{self, TREE_LIMITS};
use crate::outcome::{self, Mismatch};
use crate::partial::bind_py::ParamKind;
use crate::partial::convert::{link, plan_for};
use crate::partial::suggest::{hooks_argv, record_name};
use crate::partial::{PLAN_FILE, Plan, REPORT_FILE, bind_py};
use crate::sample::{self, Sample};
use crate::sandbox::{self, Isolation, Policy};
use crate::text::{escape_controls, format_millis, show_path, tail_lines};

/// Calls kept per function for the comparison and the timing.
const MAX_CALLS: usize = 200;
/// Seconds each side of a function's timing runs.
pub(crate) const BENCH_SECONDS: f64 = 0.3;
/// The function comparison's time limit: every chosen function's
/// recorded calls run three ways (the original, the linked function, the
/// core alone), then two timings of about [`BENCH_SECONDS`].
const CALLS_TIMEOUT: Duration = Duration::from_secs(600);
/// How the error of a function comparison starts whose process ended
/// with another exit code than 0 or with a signal; the exit and `)`
/// follow.
const CALLS_ENDED: &str = "함수 대조가 실패했습니다(종료 코드 ";

/// The signal that ended the function comparison's process (`signal 11`),
/// when `error` is [`run_calls`]'s error for a process a signal ended. An
/// exit code is none: that is the comparison's own failure. A partial
/// fill asks by this (`partial::fill`): a core whose recursion does not
/// end overflows the stack and takes the process with it, and the model
/// is shown that instead of the fill ending there.
pub(crate) fn calls_signal(error: &Error) -> Option<&str> {
    error
        .message()
        .strip_prefix(CALLS_ENDED)?
        .strip_suffix(')')
        .filter(|exit| exit.starts_with("signal "))
}

/// `compare --partial` options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartialCompareOptions {
    pub sample: PathBuf,
    pub partial: PathBuf,
    pub json: bool,
    pub target_dir: Option<PathBuf>,
    pub no_sandbox: bool,
}

/// Reads and checks `rustport-partial.json`.
pub fn read_plan(partial: &Path) -> Result<Plan, Error> {
    let path = partial.join(PLAN_FILE);
    let bytes = fsutil::read_capped(&path, fsutil::MAX_TOML_BYTES).map_err(|e| {
        Error::usage(format!(
            "부분 변환 폴더에 {PLAN_FILE}이 없습니다: {}: {e}",
            show_path(&path)
        ))
    })?;
    let plan: Plan = serde_json::from_slice(&bytes)
        .map_err(|e| Error::usage(format!("{PLAN_FILE}을 읽지 못했습니다: {e}")))?;
    validate(&plan)?;
    Ok(plan)
}

/// The plan names only what the rules could have written: identifiers,
/// the core crate's paths, the extension module of each file, boundary
/// types. The bind crate is made from it, so nothing else reaches Rust.
fn validate(plan: &Plan) -> Result<(), Error> {
    let ident = |s: &str| {
        let s = s.strip_prefix("r#").unwrap_or(s);
        !s.is_empty()
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !s.starts_with(|c: char| c.is_ascii_digit())
    };
    let core_path = |path: &str| {
        path.strip_prefix(&format!("{}::", bind_py::CORE_LIB))
            .is_some_and(|rest| rest.split("::").all(ident))
    };
    // The records' structs, as a signature names them (`crate::geom::Point`).
    let paths: BTreeMap<String, String> = plan
        .records
        .iter()
        .filter_map(|r| {
            let rest = r
                .rust_path
                .strip_prefix(&format!("{}::", bind_py::CORE_LIB))?;
            Some((rest.to_string(), r.rust_path.clone()))
        })
        .collect();
    let records: BTreeMap<&str, &bind_py::BoundRecord> =
        plan.records.iter().map(|r| (r.id.as_str(), r)).collect();
    // A Python field name may be any identifier (`이름`).
    let py_ident = |s: &str| {
        !s.is_empty()
            && s.chars().all(|c| c.is_alphanumeric() || c == '_')
            && !s.starts_with(|c: char| c.is_numeric())
    };
    for r in &plan.records {
        let fields_ok = r
            .fields
            .iter()
            .all(|f| py_ident(&f.name) && ident(&f.rust_name) && reparses(&f.owned, &paths));
        if !ident(&r.name)
            || !core_path(&r.rust_path)
            || r.rust_path.matches("::").count() != 2
            || !fields_ok
            || r.id != format!("{}:{}", r.file, r.name)
            || r.python_type != crate::partial::records::python_type(&r.file, &r.name)
        {
            return Err(Error::usage(format!(
                "{PLAN_FILE}의 레코드 항목이 규칙이 쓰는 모양이 아닙니다: {}",
                escape_controls(&r.id)
            )));
        }
    }
    let extensions = bind_py::extensions(plan.functions.iter().map(|f| f.file.as_str()));
    for f in &plan.functions {
        let types_ok = f
            .params
            .iter()
            .all(|p| ident(&p.name) && reparses(&p.owned, &paths))
            && reparses(&f.returns, &paths);
        // Keyword-only parameters come last, as Python writes them; a
        // method's own object or class first, of its record.
        let kinds_ok = f
            .params
            .windows(2)
            .all(|w| !(w[0].kind == ParamKind::KeywordOnly && w[1].kind == ParamKind::Positional))
            && f.params
                .iter()
                .enumerate()
                .all(|(i, p)| !matches!(p.kind, ParamKind::Receiver | ParamKind::Cls) || i == 0);
        let owner = f.owner.as_deref().and_then(|o| records.get(o));
        let method_ok = match (f.kind, owner) {
            (bind_py::FnKind::Function, None) => {
                f.owner.is_none() && f.id == format!("{}:{}", f.file, f.name)
            }
            (bind_py::FnKind::Function, Some(_)) => false,
            (kind, Some(record)) => {
                let first = f.params.first().map(|p| (p.kind, p.owned.as_str()));
                let receiver_ok = match kind {
                    bind_py::FnKind::Method | bind_py::FnKind::Property => {
                        first == Some((ParamKind::Receiver, record.rust_path.as_str()))
                    }
                    bind_py::FnKind::Class => {
                        first == Some((ParamKind::Cls, record.rust_path.as_str()))
                    }
                    _ => !f
                        .params
                        .iter()
                        .any(|p| matches!(p.kind, ParamKind::Receiver | ParamKind::Cls)),
                };
                receiver_ok
                    && record.file == f.file
                    && f.id == format!("{}:{}.{}", f.file, record.name, f.name)
                    && f.rust_path.starts_with(&format!("{}::", record.rust_path))
            }
            (_, None) => false,
        };
        if !ident(&f.name)
            || !core_path(&f.rust_path)
            || !types_ok
            || !kinds_ok
            || !method_ok
            || f.extension != extensions[f.file.as_str()]
        {
            return Err(Error::usage(format!(
                "{PLAN_FILE}의 함수 항목이 규칙이 쓰는 모양이 아닙니다: {}",
                escape_controls(&f.id)
            )));
        }
    }
    Ok(())
}

/// Whether `owned` is a boundary type in the bind crate's spelling; a
/// record by the plan's records (`paths`: `geom::Point` to its bind path).
fn reparses(owned: &str, paths: &BTreeMap<String, String>) -> bool {
    let core = format!("{}::", bind_py::CORE_LIB);
    let local = owned
        .replace("indexmap::", "")
        .replace(&format!("{core}py::"), "py::")
        .replace(&core, "crate::");
    let types = bind_py::Resolver {
        module: "",
        owner: None,
        records: paths,
    };
    bind_py::boundary_of(&format!("fn f(x: {local}) -> {local}"), &types)
        .is_ok_and(|b| b.params.len() == 1 && b.params[0].0 == owned && b.returns == owned)
}

/// A built extension and what keeps it.
pub struct Built {
    pub library: PathBuf,
    _work: TempDir,
    _target: Option<TempDir>,
    _lock: Option<File>,
}

/// `cargo check` of the partial folder's crates, for `convert --partial
/// --skeleton-only`.
pub fn check_build(
    partial: &Path,
    target_dir: Option<&Path>,
    isolation: Isolation,
) -> Result<(), Error> {
    build(partial, target_dir, isolation, true).map(|_| ())
}

/// Checks and builds the core and bind crates from a temporary copy:
/// the core by the converted-crate rules with no `unsafe` and
/// `#![forbid(unsafe_code)]`, the bind crate byte for byte against the
/// rules' template of the plan; then `Cargo.lock` and the downloads
/// outside the sandbox (no crate code runs), and `cargo build --release`
/// (or `check`) confined, with no Python interpreter (`PYO3_NO_PYTHON`).
pub fn build(
    partial: &Path,
    target_dir: Option<&Path>,
    isolation: Isolation,
    check: bool,
) -> Result<Built, Error> {
    let plan = read_plan(partial)?;
    build_with(partial, &template(&plan), target_dir, isolation, check)
}

/// What the rules give the bind crate of a Python plan.
fn template(plan: &Plan) -> BindTemplate<'_> {
    BindTemplate {
        files: bind_py::files(&plan.functions, &plan.records),
        env: &[("PYO3_NO_PYTHON", "1")],
        build_rs_sha256: None,
        records: &plan.records,
        runtime: CoreRuntime::Py,
        library: "librustport_bind.so",
    }
}

/// [`check_messages`] on a Python partial folder.
pub fn check_core(
    partial: &Path,
    target_dir: Option<&Path>,
    isolation: Isolation,
) -> Result<Option<CheckFailure>, Error> {
    let plan = read_plan(partial)?;
    check_messages(partial, &template(&plan), target_dir, isolation)
}

/// What the rules give a bind crate, for [`build_with`].
pub(crate) struct BindTemplate<'a> {
    /// Every file of the crate, compared byte for byte.
    pub files: BTreeMap<String, String>,
    /// Variables for the confined `cargo`.
    pub env: &'a [(&'a str, &'a str)],
    /// The SHA-256 its `build.rs` must have, when it has one (it runs at
    /// build time).
    pub build_rs_sha256: Option<&'a str>,
    /// The plan's record structs, which the core must keep as written.
    pub records: &'a [bind_py::BoundRecord],
    /// The core's runtime: the only runtime files it may hold (issue #99).
    pub runtime: CoreRuntime,
    /// The library `cargo build` makes in `release/`.
    pub library: &'a str,
}

/// Why a core crate is not built ([`check_core_source`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CoreRefusal {
    /// What the crate check does not allow, one line each.
    Check(Vec<String>),
    /// `unsafe` in the core, or a `src/lib.rs` that does not forbid it.
    Unsafe,
    /// A record struct that differs from the plan's, with how.
    Records(String),
}

impl CoreRefusal {
    /// The error a build that stops here gives.
    pub(crate) fn into_error(self) -> Error {
        match self {
            CoreRefusal::Check(problems) => Error::failed(format!(
                "core 크레이트를 빌드하지 않았습니다: 빌드 전 검사에서 허용하지 않는 내용이 {}개 나왔습니다",
                problems.len()
            ))
            .with_log(problems.join("\n")),
            CoreRefusal::Unsafe => Error::failed(
                "core 크레이트를 빌드하지 않았습니다: unsafe는 bind에만 둡니다(core의 src/lib.rs에 #![forbid(unsafe_code)], unsafe 0개)",
            ),
            CoreRefusal::Records(why) => Error::failed(format!(
                "core 크레이트를 빌드하지 않았습니다: 레코드 구조체가 계획과 다릅니다(구조체는 규칙이 쓴 그대로 둡니다): {why}"
            )),
        }
    }

    /// The same reasons one line each, for the model that wrote the code
    /// (the fill loop, stage 5B).
    pub(crate) fn reasons(&self) -> Vec<String> {
        match self {
            CoreRefusal::Check(problems) => problems.clone(),
            CoreRefusal::Unsafe => vec![
                "unsafe는 core에 둘 수 없습니다(src/lib.rs의 #![forbid(unsafe_code)], unsafe 0개)"
                    .to_string(),
            ],
            CoreRefusal::Records(why) => vec![format!(
                "레코드 구조체가 계획과 다릅니다(구조체는 규칙이 쓴 그대로 둡니다): {why}"
            )],
        }
    }
}

/// What every build of a core crate checks first, on its source at
/// `core`: the fill loop (stage 5B) runs the same function on an answer
/// before it is written into the folder, so an answer is refused for
/// exactly what a build would refuse.
///
/// - The core runs inside the original's process: no process,
///   environment, standard streams or files (issue #99).
/// - `unsafe` stays in the bind crate.
/// - The record structs are the plan's: a field of another type would
///   send every call back to the original as `type` (issue #92).
pub(crate) fn check_core_source(
    core: &Path,
    runtime: CoreRuntime,
    records: &[bind_py::BoundRecord],
) -> Result<(), CoreRefusal> {
    let checked =
        crate_check::check(core, Origin::PartialCore(runtime)).map_err(CoreRefusal::Check)?;
    let lib = fs::read_to_string(core.join("src/lib.rs")).unwrap_or_default();
    if checked.unsafe_count > 0 || !lib.contains("#![forbid(unsafe_code)]") {
        return Err(CoreRefusal::Unsafe);
    }
    crate::partial::records::check_core_structs(&core.join("src"), records)
        .map_err(CoreRefusal::Records)
}

/// The bind crate's `build.rs` (code that runs at build time) against the
/// SHA-256 the rules give it, when they give one: a crate whose build
/// script is missing or another is not built.
fn check_build_script(
    files: &BTreeMap<String, Vec<u8>>,
    sha256: Option<&str>,
) -> Result<(), Error> {
    let Some(want) = sha256 else {
        return Ok(());
    };
    let found = files.get("build.rs").map(|bytes| {
        use sha2::{Digest, Sha256};
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    });
    if found.as_deref() == Some(want) {
        Ok(())
    } else {
        Err(Error::failed(
            "bind 크레이트의 build.rs가 템플릿의 해시와 다릅니다(빌드 때 실행되는 코드라 규칙의 것만 씁니다)",
        ))
    }
}

/// [`build`] with the bind crate's template given.
pub(crate) fn build_with(
    partial: &Path,
    template: &BindTemplate,
    target_dir: Option<&Path>,
    isolation: Isolation,
    check: bool,
) -> Result<Built, Error> {
    let last = if check { Last::Check } else { Last::Build };
    build_steps(partial, template, target_dir, isolation, last).map(|(built, _)| built)
}

/// A `cargo check` of a partial folder's crates that ran and failed, for
/// a caller that reads the compiler's messages (the fill loop, stage 5B).
pub struct CheckFailure {
    /// The error [`build_with`] gives for the same failure.
    pub error: Error,
    /// cargo's JSON messages (`--message-format=json`) with every file
    /// named from its crate: the core's as `src/<module>.rs`, the bind
    /// crate's as `bind/src/..` ([`crate_relative`]).
    pub messages: Vec<u8>,
}

/// The `cargo check` of [`build_with`] with the compiler's messages kept:
/// `Some` when cargo ran and the check failed. Every step before cargo
/// (the core check, the bind crate against its template, the downloads)
/// and a cargo that did not end fail as in [`build_with`].
pub(crate) fn check_messages(
    partial: &Path,
    template: &BindTemplate,
    target_dir: Option<&Path>,
    isolation: Isolation,
) -> Result<Option<CheckFailure>, Error> {
    build_steps(partial, template, target_dir, isolation, Last::Messages)
        .map(|(_, failure)| failure)
}

/// The cargo command [`build_steps`] ends with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Last {
    /// `cargo check`.
    Check,
    /// `cargo build`.
    Build,
    /// `cargo check --message-format=json`: a failed check is not an
    /// error but a [`CheckFailure`].
    Messages,
}

/// cargo's JSON messages with the files of the build's temporary copy
/// named from their crates. cargo compiles the bind crate from its own
/// folder (`src/lib.rs`) and the core, a path dependency outside it, by
/// absolute path (`<work>/core/src/textcore.rs`); the core is what the
/// model writes and is shown, so its files become `src/<module>.rs`, the
/// bind crate's `bind/src/..`, and the temporary folder's path is taken
/// out of every other text (a message that quotes a path). A line that is
/// not JSON stays as it is.
fn crate_relative(messages: &[u8], work: &Path) -> Vec<u8> {
    let mut roots = vec![work.to_string_lossy().into_owned()];
    if let Ok(real) = work.canonicalize() {
        let real = real.to_string_lossy().into_owned();
        if !roots.contains(&real) {
            roots.push(real);
        }
    }
    fn walk(value: &mut Value, roots: &[String], key: Option<&str>) {
        match value {
            Value::String(text) => {
                let in_core = roots.iter().find_map(|root| {
                    text.strip_prefix(&format!("{root}/core/"))
                        .map(str::to_string)
                });
                if key == Some("file_name") {
                    if let Some(rest) = in_core {
                        *text = rest;
                        return;
                    }
                    let in_bind = roots.iter().find_map(|root| {
                        text.strip_prefix(&format!("{root}/bind/"))
                            .map(str::to_string)
                    });
                    if let Some(rest) = in_bind {
                        *text = format!("bind/{rest}");
                    } else if !text.starts_with('/') && !text.starts_with('<') {
                        *text = format!("bind/{text}");
                    }
                    return;
                }
                for root in roots {
                    if text.contains(root.as_str()) {
                        *text = text
                            .replace(&format!("{root}/core/"), "")
                            .replace(&format!("{root}/"), "")
                            .replace(root.as_str(), ".");
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, roots, None);
                }
            }
            Value::Object(map) => {
                for (key, item) in map.iter_mut() {
                    walk(item, roots, Some(key.as_str()));
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::with_capacity(messages.len());
    for line in messages.split(|&b| b == b'\n') {
        if line.is_empty() {
            continue;
        }
        match serde_json::from_slice::<Value>(line) {
            Ok(mut value) => {
                walk(&mut value, &roots, None);
                out.extend_from_slice(value.to_string().as_bytes());
            }
            Err(_) => out.extend_from_slice(line),
        }
        out.push(b'\n');
    }
    out
}

/// [`build_with`]'s steps, ending with the cargo command `last` names.
fn build_steps(
    partial: &Path,
    template: &BindTemplate,
    target_dir: Option<&Path>,
    isolation: Isolation,
    last: Last,
) -> Result<(Built, Option<CheckFailure>), Error> {
    let check = last != Last::Build;
    let (expected, env, build_rs_sha256, records) = (
        &template.files,
        template.env,
        template.build_rs_sha256,
        template.records,
    );
    let (target, target_tmp, lock) = match target_dir {
        Some(dir) => {
            let dir = commands::prepare_target_dir(dir)?;
            // The same lock as `compare --rust`: never through a link.
            let lock = commands::lock_target_dir(&dir)?;
            (dir, None, Some(lock))
        }
        None => {
            let tmp = fsutil::temp_dir("rustport-target-")
                .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
            (tmp.path().to_path_buf(), Some(tmp), None)
        }
    };
    // An earlier library under this name must not pass for this build's.
    // Removed as soon as the folder is ours, through no link, and a
    // removal that fails stops the build. Done again right before
    // `cargo build`, for a `release` that became a link since.
    if !check {
        commands::remove_built(&target, template.library)?;
    }
    let work = fsutil::temp_dir("rustport-partial-")
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    let tmp = work.path().join("tmp");
    fs::create_dir(&tmp)
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    // `copy_tree` skips top folders only: every file is copied. The bind
    // crate's `Cargo.lock` is the rules' template and is compared with it
    // below like its other files; a core's lock is not used (the core is a
    // path dependency of the bind crate).
    for part in ["core", "bind"] {
        fsutil::copy_tree(
            &partial.join(part),
            &work.path().join(part),
            TREE_LIMITS,
            &["target", ".git"],
        )
        .map_err(|e| Error::failed(format!("{part} 크레이트를 복사하지 못했습니다: {e}")))?;
    }
    let core = work.path().join("core");
    check_core_source(&core, template.runtime, records).map_err(CoreRefusal::into_error)?;
    // The bind crate's path dependency is a workspace root of its own too
    // (after the check, as `compare --rust` does), or cargo looks for a
    // workspace in the folders above the copy.
    commands::make_workspace_root(&core.join("Cargo.toml"))?;
    let bind = work.path().join("bind");
    let actual = fsutil::read_tree(&bind, TREE_LIMITS)
        .map_err(|e| Error::failed(format!("bind 크레이트를 읽지 못했습니다: {e}")))?;
    let mut differs: Vec<String> = expected
        .iter()
        .filter(|(rel, text)| actual.get(*rel).map(Vec::as_slice) != Some(text.as_bytes()))
        .map(|(rel, _)| rel.clone())
        .collect();
    differs.extend(
        actual
            .keys()
            .filter(|rel| !expected.contains_key(*rel))
            .cloned(),
    );
    if !differs.is_empty() {
        return Err(Error::failed(format!(
            "bind 크레이트가 규칙의 템플릿과 다릅니다(bind는 규칙만 씁니다): {}",
            differs.join(", ")
        )));
    }
    check_build_script(&actual, build_rs_sha256)?;
    let manifest = bind.join("Cargo.toml");
    let manifest_args = || -> Vec<OsString> {
        vec![
            "--color".into(),
            "never".into(),
            "--manifest-path".into(),
            manifest.clone().into(),
        ]
    };
    // The lock is the template (issue #86): fetched and built as it is,
    // never made again, so pyo3's dependencies do not move between runs.
    // A core manifest with other dependencies than the rules' fails here.
    let mut fetch: Vec<OsString> = vec!["fetch".into(), "--locked".into()];
    fetch.extend(manifest_args());
    commands::cargo_step(
        &commands::cargo_spec(fetch, &bind, &tmp, None),
        "의존성 내려받기(cargo fetch --locked, bind의 Cargo.lock 템플릿)",
    )?;
    let (cargo_home, rustup_home) = sandbox::rust_homes();
    let path_var = sandbox::host_path();
    let mut policy = Policy::base(Some(&path_var));
    policy.read(work.path());
    policy.program(Some(&path_var), "cargo".as_ref());
    if let (Some(cargo_home), Some(rustup_home)) = (&cargo_home, &rustup_home) {
        policy.toolchain(cargo_home, rustup_home);
    }
    let confine: Option<Arc<sandbox::Confinement>> = exec::Jail::new(isolation, policy)
        .confine(&[&target, &tmp])
        .map_err(|e| Error::failed(e.to_string()))?;
    let mut args: Vec<OsString> = vec![
        if check { "check" } else { "build" }.into(),
        "--release".into(),
        "--frozen".into(),
        "--target-dir".into(),
        target.clone().into(),
    ];
    if last == Last::Messages {
        args.push("--message-format=json".into());
    }
    args.extend(manifest_args());
    let mut spec = commands::cargo_spec(args, &bind, &tmp, confine);
    if let Env::Clean(vars) = &mut spec.env {
        for (name, value) in env {
            vars.push(((*name).into(), (*value).into()));
        }
    }
    let library = target.join("release").join(template.library);
    if !check {
        commands::remove_built(&target, template.library)?;
    }
    let what = if check { "cargo check" } else { "cargo build" };
    let failure = if last == Last::Messages {
        commands::cargo_step_stdout(&spec, what)?
            .err()
            .map(|(error, stdout)| CheckFailure {
                error,
                messages: crate_relative(&stdout, work.path()),
            })
    } else {
        commands::cargo_step(&spec, what)?;
        None
    };
    if !check && !library.is_file() {
        return Err(Error::failed(format!(
            "빌드 결과에 확장 모듈이 없습니다: {}",
            show_path(&library)
        )));
    }
    let built = Built {
        library,
        _work: work,
        _target: target_tmp,
        _lock: lock,
    };
    Ok((built, failure))
}

/// How a case of the linked program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Pass,
    Fail,
    Error,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Pass => "pass",
            Status::Fail => "fail",
            Status::Error => "error",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Status::Pass => "통과",
            Status::Fail => "실패",
            Status::Error => "오류",
        }
    }
}

/// One difference, on one line.
fn describe(m: &Mismatch) -> String {
    let path = m.path.as_deref().map_or(String::new(), |p| format!(" {p}"));
    let line = m
        .first_diff_line
        .map_or(String::new(), |l| format!(" {l}행"));
    format!(
        "{}{path}{line}: 기대 {} / 실제 {}",
        m.field.as_str(),
        m.expected.as_deref().unwrap_or("(없음)"),
        m.actual.as_deref().unwrap_or("(없음)")
    )
}

/// One case's results.
pub(crate) struct CaseResult {
    name: String,
    status: Status,
    error: Option<String>,
    mismatches: Vec<String>,
    original: Option<Duration>,
    partial: Option<Duration>,
    fallbacks: BTreeMap<String, BTreeMap<String, u64>>,
    /// Per function, the calls the linking code judged a failure of the
    /// core, by kind: the original's output came out, but the core was
    /// wrong (a failed case).
    core_failed: BTreeMap<String, BTreeMap<String, u64>>,
    /// Whether the linking code's record was read: without it nothing
    /// says which calls went back or why (a failed case).
    judged: bool,
}

/// Why a case whose linking-code record is missing fails (issue #87).
const UNJUDGED: &str = "판정하지 못함: 연결 코드의 판정 기록이 없습니다. 프로그램이 atexit 없이 끝났을 수 있습니다(os._exit, 시그널, exec). 원본으로 되돌아간 호출을 판정할 수 없어 실패로 셉니다";

fn millis(d: Option<Duration>) -> Value {
    d.map_or(Value::Null, |d| json!(d.as_secs_f64() * 1e3))
}

/// `rustport compare <sample> --partial <folder>`.
pub fn compare_partial(options: &PartialCompareOptions) -> Result<bool, Error> {
    let sample = sample::load(&options.sample)?;
    crate::partial::check_lang(sample.lang)?;
    let (isolation, warning) =
        commands::choose_isolation(sandbox::support(), options.no_sandbox, Trust::Untrusted)?;
    if let Some(warning) = warning {
        note!("{warning}");
    }
    if sample.lang == crate::lang::Lang::Ts {
        return crate::partial::ts::compare::compare_partial(options, &sample, isolation);
    }
    if sample.lang == crate::lang::Lang::C {
        return crate::partial::c::compare::compare_partial(options, &sample, isolation);
    }
    let plan = read_plan(&options.partial)?;
    if !options.json {
        say!(
            "샘플: {} ({}), 케이스 {}개, 부분 변환 함수 {}개",
            sample.name,
            sample.lang,
            sample.cases.len(),
            plan.functions.len()
        );
        say!("격리: {isolation}");
    }
    // The plan must be the one the rules make for its selection on this
    // sample (so the bind template and the linking follow the sample, not
    // the folder), and the linked copy is made again from the sample's
    // source: the folder's `python/` is never run.
    let again = plan_for(&options.sample, None, plan.selected.clone(), options.json)?.plan;
    if again != plan {
        return Err(Error::failed(format!(
            "{PLAN_FILE}이 이 샘플에서 규칙이 만드는 계획과 다릅니다(같은 선택으로 convert --partial을 다시 실행해 주세요)"
        )));
    }
    let built = build(
        &options.partial,
        options.target_dir.as_deref(),
        isolation,
        false,
    )?;
    let linked_dir = fsutil::temp_dir("rustport-linked-")
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    let linked = linked_dir.path().join("python");
    let src = frontend::source_folder(&sample.src_dir())?;
    fsutil::copy_tree(&src, &linked, TREE_LIMITS, &["__pycache__"])
        .map_err(|e| Error::failed(format!("원본 소스를 복사하지 못했습니다: {e}")))?;
    link(&linked, &plan)?;
    for module in plan.link_modules() {
        // A file that only defines records imports no extension.
        let Some(extension) = &module.extension else {
            continue;
        };
        let dir = Path::new(&module.file).parent().unwrap_or(Path::new(""));
        let to = linked.join(dir).join(format!("{extension}.abi3.so"));
        fs::copy(&built.library, &to).map_err(|e| {
            Error::failed(format!(
                "확장 모듈을 놓지 못했습니다: {}: {e}",
                show_path(&to)
            ))
        })?;
    }
    let linked = linked
        .canonicalize()
        .map_err(|e| Error::failed(format!("연결된 복사본을 열지 못했습니다: {e}")))?;
    let hooks_dir = frontend::py_frontend_dir();
    let ids = plan.selected.join(",");
    let mut results = Vec::new();
    let mut calls: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    // Cases whose capture left no record (issue #87): their calls were
    // never compared, so the comparison cannot pass.
    let mut unrecorded = Vec::new();
    for case in &sample.cases {
        results.push(run_case(
            &sample, case, &src, &linked, &hooks_dir, isolation,
        ));
        if !capture(&sample, case, &src, &hooks_dir, isolation, &ids, &mut calls) {
            unrecorded.push(case.name.clone());
        }
    }
    let functions = compare_calls(&linked, &hooks_dir, &calls, &plan, isolation)?;
    report(
        options,
        &sample,
        &results,
        &functions,
        &unrecorded,
        &plan.selected,
        "원본이 atexit 없이 끝났을 수 있습니다(os._exit, 시그널, exec)",
        None,
    )
}

/// The verdict of a partial comparison, written to the report and shown:
/// the cases' results, each chosen function's comparison, the cases whose
/// calls were not recorded (`ended_without`: how a run may end without
/// its record) and the functions of `selected` compared on no call
/// ([`nothing_compared`]). `boundary_us`: one crossing's cost as the
/// comparison measured it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn report(
    options: &PartialCompareOptions,
    sample: &Sample,
    results: &[CaseResult],
    functions: &BTreeMap<String, Value>,
    unrecorded: &[String],
    selected: &[String],
    ended_without: &str,
    boundary_us: Option<f64>,
) -> Result<bool, Error> {
    // Judged from the comparison's own counts, not from what was recorded:
    // a recorded call may still not be one to compare.
    let unchecked: BTreeMap<&str, String> = selected
        .iter()
        .filter_map(|id| Some((id.as_str(), nothing_compared(functions.get(id))?)))
        .collect();
    let passed = results.iter().filter(|r| r.status == Status::Pass).count();
    // The linked function against the original, and the core judged on
    // every recorded call (the linking code hides a wrong core by going
    // back to the original; the core is still wrong).
    let different: u64 = functions.values().map(function_failures).sum();
    // Calls that went back to the original, by reason, and the calls the
    // linking code judged a core failure, by kind, over every case.
    let mut fallback_reasons: BTreeMap<String, u64> = BTreeMap::new();
    let mut core_failed: BTreeMap<String, u64> = BTreeMap::new();
    for r in results {
        for (why, count) in by_reason(&r.fallbacks) {
            *fallback_reasons.entry(why).or_default() += count;
        }
        for (kind, count) in by_reason(&r.core_failed) {
            *core_failed.entry(kind).or_default() += count;
        }
    }
    let report = json!({
        "schema_version": 1,
        "sample": sample.name,
        "passed": passed,
        "fallback_reasons": fallback_reasons,
        "core_failed": core_failed,
        "cases": results.iter().map(|r| json!({
            "name": r.name,
            "status": r.status.as_str(),
            "error": r.error,
            "mismatches": r.mismatches,
            "original_ms": millis(r.original),
            "partial_ms": millis(r.partial),
            "fallbacks": r.fallbacks,
            "core_failed": r.core_failed,
            "judged": r.judged,
        })).collect::<Vec<_>>(),
        "functions": functions,
        "unrecorded_cases": unrecorded,
        "unchecked_functions": unchecked.keys().collect::<Vec<_>>(),
        "unchecked_reasons": unchecked,
        "boundary_us": boundary_us,
        "original_ms": results.iter().map(|r| r.original.map_or(0.0, |d| d.as_secs_f64() * 1e3)).sum::<f64>(),
        "partial_ms": results.iter().map(|r| r.partial.map_or(0.0, |d| d.as_secs_f64() * 1e3)).sum::<f64>(),
    });
    let text = serde_json::to_string_pretty(&report)
        .map_err(|e| Error::failed(format!("JSON을 만들지 못했습니다: {e}")))?;
    let report_path = options.partial.join(REPORT_FILE);
    // The folder may come from someone else, and every comparison writes
    // into it: the report is put there as a new file, never written
    // through a link under its name (as issue #191's two places).
    fsutil::replace_file(&report_path, format!("{text}\n").as_bytes()).map_err(|e| {
        Error::failed(format!(
            "보고서를 쓰지 못했습니다: {}: {e}",
            show_path(&report_path)
        ))
    })?;
    if options.json {
        say!("{text}");
    } else {
        print_report(results, functions);
        if !fallback_reasons.is_empty() {
            say!(
                "원본으로 되돌아간 호출(케이스 합계, 이유별): {}",
                shown_reasons(&fallback_reasons)
            );
        }
        if !core_failed.is_empty() {
            say!(
                "core 실패(케이스 합계, 종류별): {}",
                shown_reasons(&core_failed)
            );
        }
        if !unrecorded.is_empty() {
            say!(
                "함수 대조: 기록하지 못한 케이스 {}개({}): {ended_without}. 그 케이스의 호출을 대조하지 못해 실패로 셉니다",
                unrecorded.len(),
                escape_controls(&unrecorded.join(", "))
            );
        }
        if let Some(us) = boundary_us {
            say!("경계 1회 실측: {us:.2}µs(연결 코드의 스텁으로 숫자 하나를 넘기고 받는 호출)");
        }
        for (id, why) in &unchecked {
            say!(
                "함수 대조: {}: 비교한 호출이 없어 실패로 셉니다: {}",
                escape_controls(id),
                escape_controls(why)
            );
        }
        say!(
            "결과: 케이스 {passed}/{} 통과, 함수 대조 차이 {different}개, 원본 합계 {}, 부분 변환 합계 {}",
            results.len(),
            total(results.iter().map(|r| r.original)),
            total(results.iter().map(|r| r.partial))
        );
        say!("보고서: {}", show_path(&report_path));
    }
    Ok(passes(
        passed,
        results.len(),
        different,
        unrecorded.len(),
        unchecked.len(),
    ))
}

/// Why no call of a chosen function was compared, from its entry in the
/// comparison's report, or None when one was. A call compares the
/// function when it says something of the core (`compared`, counted by
/// each language's comparison): the core returned a value that was held
/// against the original's, or it failed. A call that only went back to
/// the original says nothing, since a core that is still `todo!()` gives
/// the same. So a function fails the comparison when every call of it
/// could not be recorded (PR #140's review: a string with an unpaired
/// surrogate), went back before the core ran (PR #179's review: a `float`
/// parameter given only `int`s; an `int` beyond i64) or raised in the
/// original (issue #186). An entry without the count has no such call.
/// None too for a function whose module could not be imported (`error`),
/// which fails already.
fn nothing_compared(f: Option<&Value>) -> Option<String> {
    let none = "기록된 호출이 없습니다(그 함수를 부르는 케이스를 더해 주세요)";
    let Some(f) = f else {
        return Some(none.to_string());
    };
    let n = |key: &str| f[key].as_u64().unwrap_or(0);
    if n("compared") > 0 || f["error"].is_string() {
        return None;
    }
    // TypeScript counts a call the original answers otherwise outside its
    // case among the `unusable`; Python compares it all the same.
    // (`original_differs`: how many of them.)
    let differs = n("original_differs").min(n("unusable"));
    let mut parts = Vec::new();
    if n("unusable") > differs {
        parts.push(format!(
            "인자나 결과를 기록할 수 없는 호출 {}개",
            n("unusable") - differs
        ));
    }
    if differs > 0 {
        parts.push(format!(
            "케이스 밖에서 원본이 다르게 답하는 호출 {differs}개"
        ));
    }
    let back: BTreeMap<String, u64> = f["fallbacks"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(why, count)| Some((why.clone(), count.as_u64()?)))
        .collect();
    if !back.is_empty() {
        parts.push(format!(
            "core가 값을 돌려주지 않고 원본으로 되돌아간 호출({})",
            shown_reasons(&back)
        ));
    }
    if parts.is_empty() {
        return Some(match n("calls") {
            0 => none.to_string(),
            calls => format!("호출 {calls}개 가운데 core가 값을 돌려준 것이 없습니다"),
        });
    }
    Some(format!(
        "모든 호출이 비교할 수 없는 것입니다: {}",
        parts.join(", ")
    ))
}

/// Whether a partial comparison passes: every case passed (judged), no
/// function differs, every case's calls were recorded and every chosen
/// function was compared on at least one call (issue #87).
fn passes(
    passed: usize,
    cases: usize,
    different: u64,
    unrecorded: usize,
    unchecked: usize,
) -> bool {
    passed == cases && different == 0 && unrecorded == 0 && unchecked == 0
}

fn total(times: impl Iterator<Item = Option<Duration>>) -> String {
    let mut sum = Duration::ZERO;
    for t in times {
        match t {
            Some(t) => sum += t,
            None => return "-".to_string(),
        }
    }
    format_millis(sum)
}

fn run_case(
    sample: &Sample,
    case: &crate::sample::Case,
    src: &Path,
    linked: &Path,
    hooks_dir: &Path,
    isolation: Isolation,
) -> CaseResult {
    // The original runs under the same wrapper (`partial_hooks.py run`) as
    // the linked program, from the sample's source, so both times carry
    // the wrapper's fixed cost (Momus's review of PR #90, issue #92: only
    // the linked program's did).
    let record = record_name("run");
    let hooked = |dir: &Path, linked: Option<&Path>| {
        let argv = sample::expand(&sample.run, dir, None);
        hooks_argv(&argv, dir, "run", &record, "-").map(|full| {
            let jail = commands::original_jail(isolation, &full, dir, linked, Some(hooks_dir))
                .script(commands::run_script(&sample.run, dir));
            (full, jail)
        })
    };
    run_linked(
        case,
        hooked(src, None),
        hooked(linked, Some(linked)),
        &record,
        UNJUDGED,
    )
}

/// One case of the linked program: `original` (the original program under
/// the same wrapper as `run`, only timed), then `run` (the argv and its
/// jail; None when the run's argv has no script to hook), whose linking
/// code writes its judgement to `record` at exit. A case without that
/// record fails, `unjudged` saying why.
pub(crate) fn run_linked(
    case: &crate::sample::Case,
    original: Option<(Vec<OsString>, exec::Jail)>,
    run: Option<(Vec<OsString>, exec::Jail)>,
    record: &str,
    unjudged: &str,
) -> CaseResult {
    let original_time =
        original.and_then(|(argv, jail)| exec::run_case(&argv, case, &jail).ok().map(|(_, t)| t));
    let mut result = CaseResult {
        name: case.name.clone(),
        status: Status::Error,
        error: None,
        mismatches: Vec::new(),
        original: original_time,
        partial: None,
        fallbacks: BTreeMap::new(),
        core_failed: BTreeMap::new(),
        judged: false,
    };
    let expected = match outcome::read_expected(case) {
        Ok(expected) => expected,
        Err(e) => {
            result.error = Some(e.to_string());
            return result;
        }
    };
    let Some((full, jail)) = run else {
        result.error = Some("[original] run에서 스크립트 인자를 찾지 못했습니다".to_string());
        return result;
    };
    match exec::run_case(&full, case, &jail) {
        Ok((mut observed, time)) => {
            result.partial = Some(time);
            // The record is written at exit (`atexit`): a program ending
            // without it (`os._exit`, a signal, `exec`) leaves none, and
            // an empty record would read as "nothing went back".
            if let Some(bytes) = observed.files.remove(record)
                && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
                && let Ok(fallbacks) = serde_json::from_value(value["fallbacks"].clone())
                && let Ok(core_failed) = serde_json::from_value(value["core_failed"].clone())
            {
                result.fallbacks = fallbacks;
                result.core_failed = core_failed;
                result.judged = true;
            }
            if let Some(modes) = &mut observed.modes {
                modes.remove(record);
            }
            let mismatches = outcome::compare(&expected, &observed, case.stderr);
            result.mismatches = mismatches.iter().map(describe).collect();
            if !result.judged {
                result.mismatches.push(unjudged.to_string());
            }
            // The output matched because the calls went back to the
            // original; the core still failed them.
            let failed = by_reason(&result.core_failed);
            if !failed.is_empty() {
                result.mismatches.push(format!(
                    "core 실패 {}번({}): 원본으로 되돌아가 출력은 같지만 Rust 코드가 틀렸습니다",
                    failed.values().sum::<u64>(),
                    shown_failures(&result.core_failed)
                ));
            }
            result.status = if result.mismatches.is_empty() {
                Status::Pass
            } else {
                Status::Fail
            };
        }
        Err(e) => result.error = Some(e.to_string()),
    }
    result
}

/// Runs the original on one case with `partial_hooks.py capture` and adds
/// the chosen functions' calls to `calls`. False when the run left no
/// record to read (written at exit, so not after `os._exit`).
fn capture(
    sample: &Sample,
    case: &crate::sample::Case,
    src: &Path,
    hooks_dir: &Path,
    isolation: Isolation,
    ids: &str,
    calls: &mut BTreeMap<String, Vec<Value>>,
) -> bool {
    let record = record_name("capture");
    let argv = sample::expand(&sample.run, src, None);
    let Some(full) = hooks_argv(&argv, src, "capture", &record, ids) else {
        return false;
    };
    let jail = commands::original_jail(isolation, &full, src, None, Some(hooks_dir));
    capture_with(case, &full, &jail, &record, calls)
}

/// Runs one case with `full` in `jail`, whose hooks write the chosen
/// functions' calls to `record` at exit, and adds them to `calls`. False
/// when the run left no record to read.
pub(crate) fn capture_with(
    case: &crate::sample::Case,
    full: &[OsString],
    jail: &exec::Jail,
    record: &str,
    calls: &mut BTreeMap<String, Vec<Value>>,
) -> bool {
    let Ok((observed, _)) = exec::run_case(full, case, jail) else {
        return false;
    };
    let Some(value) = observed
        .files
        .get(record)
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
        .filter(|value| value["calls"].is_object())
    else {
        return false;
    };
    for (id, list) in value["calls"].as_object().into_iter().flatten() {
        let kept = calls.entry(id.clone()).or_default();
        for call in list.as_array().into_iter().flatten() {
            if kept.len() < MAX_CALLS {
                kept.push(call.clone());
            }
        }
    }
    true
}

/// Runs `partial_calls.py` on the linked copy, confined as a case of the
/// original runs (`original_jail`, `Stage::Case`), not as one of
/// rustport's own tools: it imports the project's code and loads the
/// built extension (Argus's review of PR #84). Per function of `plan`:
/// the parameters the original takes only by name (`keyword_only`), and
/// how to reach it (`functions`: its extension name, the module global of
/// the original, a method's class and kind).
fn compare_calls(
    linked: &Path,
    hooks_dir: &Path,
    calls: &BTreeMap<String, Vec<Value>>,
    plan: &Plan,
    isolation: Isolation,
) -> Result<BTreeMap<String, Value>, Error> {
    if calls.is_empty() {
        return Ok(BTreeMap::new());
    }
    let keyword_only: BTreeMap<&str, Vec<String>> = plan
        .functions
        .iter()
        .map(|f| (f.id.as_str(), f.keyword_only()))
        .collect();
    let functions: BTreeMap<&str, Value> = plan
        .functions
        .iter()
        .map(|f| {
            (
                f.id.as_str(),
                json!({
                    "name": f.name,
                    "ext_name": f.ext_name(),
                    "original": f.original_name(),
                    "class": f.class_name(),
                    "kind": f.kind,
                }),
            )
        })
        .collect();
    let input = serde_json::to_string(
        &json!({"calls": calls, "keyword_only": keyword_only, "functions": functions}),
    )
    .map_err(|e| Error::failed(format!("JSON을 만들지 못했습니다: {e}")))?;
    let argv: Vec<OsString> = vec![
        "python3".into(),
        "-I".into(),
        "-B".into(),
        hooks_dir.join("partial_calls.py").into(),
        linked.into(),
        "calls.json".into(),
        BENCH_SECONDS.to_string().into(),
    ];
    let value = run_calls(argv, &input, linked, hooks_dir, isolation)?;
    Ok(value["functions"]
        .as_object()
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default())
}

/// The file the function comparison writes its report to, in its working
/// folder (issue #99). Its stdout is never read: the core runs in the same
/// process and could print a report of its own there. The core cannot
/// make this file (the partial core check leaves it no file, process,
/// environment or standard stream), so its name need not be hidden; the
/// comparison creates it only if it does not exist yet.
pub(crate) const CALLS_REPORT: &str = "calls-report.json";

/// Runs a language's function comparison (`argv`, reading `calls.json`,
/// which holds `input`, from its working folder) on the linked copy,
/// confined as a case of the original runs, and returns the JSON it wrote
/// to [`CALLS_REPORT`]. No report file fails, whatever the exit code and
/// stdout say.
pub(crate) fn run_calls(
    argv: Vec<OsString>,
    input: &str,
    linked: &Path,
    hooks_dir: &Path,
    isolation: Isolation,
) -> Result<Value, Error> {
    let dir = fsutil::temp_dir("rustport-calls-")
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    let input_dir = dir.path().join("input");
    fs::create_dir(&input_dir)
        .and_then(|()| fs::write(input_dir.join("calls.json"), input))
        .map_err(|e| Error::failed(format!("함수 대조 입력을 쓰지 못했습니다: {e}")))?;
    let case = sample::Case {
        name: "function-comparison".to_string(),
        dir: dir.path().to_path_buf(),
        args: Vec::new(),
        stdin: None,
        env: BTreeMap::new(),
        stderr: sample::StderrMode::Ignore,
        timeout: CALLS_TIMEOUT,
    };
    let jail = commands::original_jail(isolation, &argv, linked, Some(linked), Some(hooks_dir));
    let (observed, _) = exec::run_case(&argv, &case, &jail)
        .map_err(|e| Error::failed(format!("함수 대조를 실행하지 못했습니다: {e}")))?;
    if observed.exit != "0" {
        return Err(
            Error::failed(format!("{CALLS_ENDED}{})", escape_controls(&observed.exit)))
                .with_log(tail_lines(&observed.stderr, 20)),
        );
    }
    let Some(report) = observed.files.get(CALLS_REPORT) else {
        return Err(Error::failed(format!(
            "함수 대조 보고서 파일({CALLS_REPORT})이 없어 실패로 닫습니다(표준 출력은 읽지 않습니다)"
        ))
        .with_log(tail_lines(&observed.stderr, 20)));
    };
    serde_json::from_slice(report).map_err(|e| {
        Error::failed(format!(
            "함수 대조 보고서({CALLS_REPORT})를 읽지 못했습니다: {e}"
        ))
        .with_log(tail_lines(&observed.stderr, 20))
    })
}

/// What fails one function of the comparison (`partial_calls.py`'s
/// report): calls where the linked function differs from the original,
/// calls where the core failed (`core_failed`: judged by the linking code
/// where the call went back, or on the core's own answer to the recorded
/// arguments), calls where the original changed an argument in place
/// (`args_changed`: the core would change a copy) and a module the
/// comparison could not import (`error`, one). Calls going back for a
/// value of another type (`type`) never reached the core and fail
/// nothing.
fn function_failures(f: &Value) -> u64 {
    let n = |key: &str| f[key].as_u64().unwrap_or(0);
    n("different") + n("core_failed") + n("args_changed") + u64::from(f["error"].is_string())
}

/// `textcore.py:fingerprint int-range 1, textcore.py:near_pairs panic 2`.
fn shown_failures(failed: &BTreeMap<String, BTreeMap<String, u64>>) -> String {
    failed
        .iter()
        .flat_map(|(id, kinds)| {
            kinds.iter().map(move |(kind, count)| {
                format!("{} {} {count}", escape_controls(id), escape_controls(kind))
            })
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Fallback counts of one case (function to reason to count), by reason.
fn by_reason(fallbacks: &BTreeMap<String, BTreeMap<String, u64>>) -> BTreeMap<String, u64> {
    let mut out: BTreeMap<String, u64> = BTreeMap::new();
    for reasons in fallbacks.values() {
        for (why, count) in reasons {
            *out.entry(why.clone()).or_default() += count;
        }
    }
    out
}

/// `int-range 2, type 1`. A value of another type is a boundary mismatch,
/// not a failure of the core (it never reached it), and says so.
fn shown_reasons(reasons: &BTreeMap<String, u64>) -> String {
    reasons
        .iter()
        .map(|(why, count)| {
            if why == "type" {
                format!("type {count}(경계 타입 불일치: core에 닿지 않음)")
            } else {
                format!("{} {count}", escape_controls(why))
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn print_report(results: &[CaseResult], functions: &BTreeMap<String, Value>) {
    for r in results {
        let time = |t: Option<Duration>| t.map_or_else(|| "-".to_string(), format_millis);
        let reasons = by_reason(&r.fallbacks);
        let back: u64 = reasons.values().sum();
        let back = if back > 0 {
            format!(
                "  원본으로 되돌아간 호출 {back}번({})",
                shown_reasons(&reasons)
            )
        } else {
            String::new()
        };
        say!(
            "{}  {:<24} 원본 {}  부분 변환 {}{back}",
            r.status.label(),
            escape_controls(&r.name),
            time(r.original),
            time(r.partial)
        );
        if let Some(error) = &r.error {
            say!("      {}", escape_controls(error));
        }
        for m in &r.mismatches {
            say!("      {}", escape_controls(m));
        }
    }
    for (id, f) in functions {
        if let Some(error) = f["error"].as_str() {
            say!(
                "함수 {}: 대조하지 못했습니다(실패로 셉니다): {}",
                escape_controls(id),
                escape_controls(error)
            );
            continue;
        }
        let n = |key: &str| f[key].as_u64().unwrap_or(0);
        let reasons: BTreeMap<String, u64> = f["fallbacks"]
            .as_object()
            .map(|m| {
                m.iter()
                    .filter_map(|(why, count)| Some((why.clone(), count.as_u64()?)))
                    .collect()
            })
            .unwrap_or_default();
        let back: u64 = reasons.values().sum();
        let back = if back > 0 {
            format!("{back}({})", shown_reasons(&reasons))
        } else {
            "0".to_string()
        };
        let kinds: BTreeMap<String, u64> = f["core_failed_kinds"]
            .as_object()
            .map(|m| {
                m.iter()
                    .filter_map(|(kind, count)| Some((kind.clone(), count.as_u64()?)))
                    .collect()
            })
            .unwrap_or_default();
        let failed = if kinds.is_empty() {
            n("core_failed").to_string()
        } else {
            format!("{}({})", n("core_failed"), shown_reasons(&kinds))
        };
        say!(
            "함수 {}: 호출 {}개 중 같음 {}, 다름 {}, 원본으로 되돌아감 {back}, 기록할 수 없음 {}, core 실패 {failed}",
            escape_controls(id),
            n("calls"),
            n("same"),
            n("different"),
            n("unusable"),
        );
        if n("args_changed") > 0 {
            say!(
                "      원본이 인자를 제자리에서 바꾼 호출 {}개(core는 사본을 바꾸므로 실패로 셉니다)",
                n("args_changed")
            );
        }
        if n("core_int_range") > 0 {
            say!(
                "      core 직접 호출이 i64 밖 int로 원본에 되돌아간 호출 {}개(인자와 원본 결과가 i64 안이면 core 실패에 셉니다)",
                n("core_int_range")
            );
        }
        for shown in f["shown"]
            .as_array()
            .into_iter()
            .chain(f["core_failed_shown"].as_array())
            .chain(f["core_int_range_shown"].as_array())
            .chain(f["args_changed_shown"].as_array())
            .flatten()
        {
            say!("      {}", escape_controls(&shown.to_string()));
        }
        if let Some(bench) = f.get("bench") {
            say!(
                "      호출당 원본 {:.1}µs, Rust {:.1}µs ({:.1}배)",
                bench["original_us"].as_f64().unwrap_or(0.0),
                bench["rust_us"].as_f64().unwrap_or(0.0),
                bench["speedup"].as_f64().unwrap_or(0.0)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `compare --partial` takes the `--target-dir` lock as `compare
    /// --rust` does: a `.rustport.lock` that is a link is an error, and
    /// nothing is made where it points.
    #[test]
    fn the_target_dir_lock_goes_through_no_link() {
        let tmp = tempfile::tempdir().unwrap();
        let target = commands::prepare_target_dir(&tmp.path().join("t")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("made"), target.join(".rustport.lock")).unwrap();
        let template = BindTemplate {
            files: BTreeMap::new(),
            env: &[],
            build_rs_sha256: None,
            records: &[],
            runtime: CoreRuntime::Py,
            library: "x.so",
        };
        let result = build_with(
            &tmp.path().join("no-partial"),
            &template,
            Some(&target),
            Isolation::Off,
            true,
        );
        let message = result
            .err()
            .expect("the lock is refused")
            .message()
            .to_string();
        assert!(message.contains("잠그지 못했습니다"), "{message}");
        assert!(!tmp.path().join("made").exists());
    }

    /// The earlier library is removed as soon as the build folder is
    /// locked, before anything is copied or run, and a removal that fails
    /// stops the build: a library that could not be removed would pass for
    /// this build's.
    #[test]
    fn an_earlier_library_is_removed_before_anything_else() {
        let tmp = tempfile::tempdir().unwrap();
        let template = BindTemplate {
            files: BTreeMap::new(),
            env: &[],
            build_rs_sha256: None,
            records: &[],
            runtime: CoreRuntime::Py,
            library: "x.so",
        };
        let build = |target: &Path, check: bool| -> String {
            build_with(
                &tmp.path().join("no-partial"),
                &template,
                Some(target),
                Isolation::Off,
                check,
            )
            .err()
            .expect("there is no partial folder to build")
            .message()
            .to_string()
        };

        // Removed, then the build goes on to its next step and fails there.
        let target = commands::prepare_target_dir(&tmp.path().join("t")).unwrap();
        fs::create_dir(target.join("release")).unwrap();
        fs::write(target.join("release/x.so"), "old").unwrap();
        let message = build(&target, false);
        assert!(message.contains("복사하지 못했습니다"), "{message}");
        assert!(!target.join("release/x.so").exists());

        // `--check` builds no library and removes none.
        fs::write(target.join("release/x.so"), "old").unwrap();
        let message = build(&target, true);
        assert!(message.contains("복사하지 못했습니다"), "{message}");
        assert!(target.join("release/x.so").exists());

        // What cannot be removed stops the build with that as the reason.
        fs::remove_file(target.join("release/x.so")).unwrap();
        fs::create_dir(target.join("release/x.so")).unwrap();
        let message = build(&target, false);
        assert!(
            message.contains("이전 빌드 결과를 지우지 못했습니다"),
            "{message}"
        );
    }

    /// Each part of the verdict fails the comparison on its own (issue
    /// #87): a case left without its capture record and a chosen function
    /// no recorded call reached fail it even when every case passed.
    #[test]
    fn each_part_of_the_verdict_fails_the_comparison() {
        assert!(passes(15, 15, 0, 0, 0));
        assert!(!passes(14, 15, 0, 0, 0));
        assert!(!passes(15, 15, 1, 0, 0));
        assert!(!passes(15, 15, 0, 1, 0));
        assert!(!passes(15, 15, 0, 0, 1));
    }

    /// A chosen function compared on no call says why, as each language's
    /// report counts it (`compared`); one compared call is enough. A call
    /// that went back to the original without a value of the core is not
    /// one (docs/partial.md): until the review of PR #179 two calls that
    /// went back for their type passed as compared.
    #[test]
    fn a_function_compared_on_no_call_says_why() {
        let none = "기록된 호출이 없습니다(그 함수를 부르는 케이스를 더해 주세요)";
        let all = "모든 호출이 비교할 수 없는 것입니다: ";
        let back = "core가 값을 돌려주지 않고 원본으로 되돌아간 호출";
        let cases = [
            (None, Some(none.to_string())),
            // Python: `calls` leaves the unusable ones out.
            (
                Some(json!({"calls": 0, "compared": 0, "same": 0, "different": 0, "unusable": 0})),
                Some(none.to_string()),
            ),
            (
                Some(json!({"calls": 0, "compared": 0, "same": 0, "different": 0, "unusable": 3})),
                Some(format!("{all}인자나 결과를 기록할 수 없는 호출 3개")),
            ),
            (
                Some(json!({"calls": 1, "compared": 1, "same": 1, "different": 0, "unusable": 9})),
                None,
            ),
            (
                Some(json!({"calls": 1, "compared": 1, "same": 0, "different": 1, "unusable": 9})),
                None,
            ),
            // Every call went back before the core ran, or the core gave
            // no value: the linked function's answers are the original's.
            (
                Some(json!({"calls": 2, "compared": 0, "same": 2, "different": 0,
                    "fallbacks": {"type": 2}})),
                Some(format!(
                    "{all}{back}(type 2(경계 타입 불일치: core에 닿지 않음))"
                )),
            ),
            (
                Some(
                    json!({"calls": 3, "compared": 0, "same": 3, "different": 0, "unusable": 1,
                    "fallbacks": {"exception": 1, "int-range": 1, "panic": 1}}),
                ),
                Some(format!(
                    "{all}인자나 결과를 기록할 수 없는 호출 1개, {back}(exception 1, int-range 1, panic 1)"
                )),
            ),
            (
                Some(json!({"calls": 3, "compared": 1, "same": 3, "different": 0,
                    "fallbacks": {"type": 2}})),
                None,
            ),
            // A count that is not there is no call compared.
            (
                Some(json!({"calls": 2, "same": 2, "different": 0})),
                Some("호출 2개 가운데 core가 값을 돌려준 것이 없습니다".to_string()),
            ),
            (Some(json!({"error": "calc import: SystemExit: 0"})), None),
            // TypeScript: `calls` holds them.
            (
                Some(json!({"calls": 5, "compared": 0, "same": 2, "unusable": 3,
                    "original_differs": 2, "fallbacks": {"surrogate": 2}})),
                Some(format!(
                    "{all}인자나 결과를 기록할 수 없는 호출 1개, 케이스 밖에서 원본이 다르게 답하는 호출 2개, {back}(surrogate 2)"
                )),
            ),
            (
                Some(json!({"calls": 5, "compared": 1, "same": 3, "unusable": 2,
                    "original_differs": 0, "fallbacks": {"surrogate": 2}})),
                None,
            ),
            // C: every call refused by the bind's checks.
            (
                Some(json!({"calls": 5, "compared": 0, "unusable": 0, "fallbacks": {"null": 5}})),
                Some(format!("{all}{back}(null 5)")),
            ),
        ];
        for (entry, why) in cases {
            assert_eq!(nothing_compared(entry.as_ref()), why, "{entry:?}");
        }
    }

    /// Only a function comparison a signal ended is one the fill shows
    /// the model: an exit code is the comparison's own failure, and any
    /// other error has another text.
    #[test]
    fn the_signal_that_ended_a_function_comparison_is_read_from_its_error() {
        let ended = |exit: &str| Error::failed(format!("{CALLS_ENDED}{exit})"));
        assert_eq!(
            ended("signal 11").message(),
            "함수 대조가 실패했습니다(종료 코드 signal 11)"
        );
        assert_eq!(calls_signal(&ended("signal 11")), Some("signal 11"));
        assert_eq!(calls_signal(&ended("signal 6")), Some("signal 6"));
        assert_eq!(calls_signal(&ended("1")), None);
        assert_eq!(calls_signal(&ended("101")), None);
        // The same words in another error, or the text cut short.
        assert_eq!(
            calls_signal(&Error::failed("함수 대조를 실행하지 못했습니다: signal 11")),
            None
        );
        assert_eq!(
            calls_signal(&Error::failed(
                "함수 대조가 실패했습니다(종료 코드 signal 11"
            )),
            None
        );
        assert_eq!(
            calls_signal(&Error::failed(
                "x 함수 대조가 실패했습니다(종료 코드 signal 11)"
            )),
            None
        );
    }

    /// The function comparison's report is its file, never its stdout
    /// (issue #99): code inside the comparison's process that prints a
    /// report of its own and ends the process with 0 (what a core could do
    /// with the partial core check off: Argus's `println!` and `exit(0)`)
    /// fails the comparison, in both languages. Here it is the project's
    /// module or the TS linking helper, loaded by the real comparison as
    /// the core is. Without it, the comparison's own report is read.
    #[test]
    fn a_report_printed_on_stdout_is_not_the_report() {
        let isolation = crate::convert::isolation().unwrap();
        let forged = r#"{"functions": {"m.py:f": {"calls": 777, "same": 777}, "m.ts:f": {"calls": 777, "same": 777}}, "boundary_us": 0.1}"#;
        let argv = |program: &[&str], script: PathBuf, linked: &Path| -> Vec<OsString> {
            let mut argv: Vec<OsString> = program.iter().map(OsString::from).collect();
            argv.extend([
                script.into(),
                linked.into(),
                "calls.json".into(),
                "0.01".into(),
            ]);
            argv
        };

        let py = tempfile::tempdir().unwrap();
        let linked = py.path().canonicalize().unwrap();
        let hooks = frontend::py_frontend_dir();
        let py_argv = argv(
            &["python3", "-I", "-B"],
            hooks.join("partial_calls.py"),
            &linked,
        );
        let input =
            json!({"calls": {"m.py:f": [{"args": [], "result": 1}]}, "functions": {}}).to_string();
        fs::write(
            linked.join("m.py"),
            format!("import os\nos.write(1, b'{forged}')\nos._exit(0)\n"),
        )
        .unwrap();
        let err = run_calls(py_argv.clone(), &input, &linked, &hooks, isolation).unwrap_err();
        assert!(err.to_string().contains(CALLS_REPORT), "{err}");
        // Without the extension the function is an error in the report.
        fs::write(linked.join("m.py"), "def f():\n    return 1\n").unwrap();
        let report = run_calls(py_argv, &input, &linked, &hooks, isolation).unwrap();
        assert!(
            report["functions"]["m.py:f"]["error"]
                .as_str()
                .is_some_and(|e| e.contains("m import")),
            "{report}"
        );

        let ts = tempfile::tempdir().unwrap();
        let linked = ts.path().canonicalize().unwrap();
        let hooks = frontend::ts_frontend_dir();
        let ts_argv = argv(
            &["node", "--disable-warning=ExperimentalWarning"],
            hooks.join("partial_calls.mjs"),
            &linked,
        );
        let input = json!({"calls": {}, "functions": {}}).to_string();
        fs::write(
            linked.join("__rustport_link.cjs"),
            format!("require(\"node:fs\").writeSync(1, '{forged}');\nprocess.exit(0);\n"),
        )
        .unwrap();
        let err = run_calls(ts_argv.clone(), &input, &linked, &hooks, isolation).unwrap_err();
        assert!(err.to_string().contains(CALLS_REPORT), "{err}");
        fs::write(
            linked.join("__rustport_link.cjs"),
            "module.exports = { ext: { rustportEcho: (x) => [0, x] }, lookup() {} };\n",
        )
        .unwrap();
        let report = run_calls(ts_argv, &input, &linked, &hooks, isolation).unwrap();
        assert!(report["boundary_us"].as_f64().is_some(), "{report}");
        assert_eq!(report["functions"], json!({}), "{report}");
    }

    /// The function comparison's input (`calls.json`, which holds the
    /// original's answers) is gone before the project or the core loads
    /// (issue #99, Argus on PR #100: a core that read it through another
    /// runtime answered with the recorded results). Here the project's
    /// module (Python) and the TS linking helper end the process with 9 when
    /// they can still open it; both comparisons run to their report.
    #[test]
    fn the_comparison_input_is_gone_before_the_project_loads() {
        let isolation = crate::convert::isolation().unwrap();
        let argv = |program: &[&str], script: PathBuf, linked: &Path| -> Vec<OsString> {
            let mut argv: Vec<OsString> = program.iter().map(OsString::from).collect();
            argv.extend([
                script.into(),
                linked.into(),
                "calls.json".into(),
                "0.01".into(),
            ]);
            argv
        };

        let py = tempfile::tempdir().unwrap();
        let linked = py.path().canonicalize().unwrap();
        let hooks = frontend::py_frontend_dir();
        let py_argv = argv(
            &["python3", "-I", "-B"],
            hooks.join("partial_calls.py"),
            &linked,
        );
        let input =
            json!({"calls": {"m.py:f": [{"args": [], "result": 1}]}, "functions": {}}).to_string();
        fs::write(
            linked.join("m.py"),
            "import os\ntry:\n    open('calls.json').close()\n    os._exit(9)\nexcept FileNotFoundError:\n    pass\n\ndef f():\n    return 1\n",
        )
        .unwrap();
        let report = run_calls(py_argv, &input, &linked, &hooks, isolation).unwrap();
        assert!(
            report["functions"]["m.py:f"]["error"]
                .as_str()
                .is_some_and(|e| e.contains("m import")),
            "{report}"
        );

        let ts = tempfile::tempdir().unwrap();
        let linked = ts.path().canonicalize().unwrap();
        let hooks = frontend::ts_frontend_dir();
        let ts_argv = argv(
            &["node", "--disable-warning=ExperimentalWarning"],
            hooks.join("partial_calls.mjs"),
            &linked,
        );
        let input = json!({"calls": {}, "functions": {}}).to_string();
        fs::write(
            linked.join("__rustport_link.cjs"),
            "if (require(\"node:fs\").existsSync(\"calls.json\")) process.exit(9);\nmodule.exports = { ext: { rustportEcho: (x) => [0, x] }, lookup() {} };\n",
        )
        .unwrap();
        let report = run_calls(ts_argv, &input, &linked, &hooks, isolation).unwrap();
        assert_eq!(report["functions"], json!({}), "{report}");
    }

    /// The build script is checked by its hash, also when it is missing.
    #[test]
    fn the_build_script_must_have_the_templates_hash() {
        let template = crate::partial::ts::bind::BUILD_RS;
        let want = crate::partial::ts::bind::BUILD_RS_SHA256;
        let with =
            |text: &str| BTreeMap::from([("build.rs".to_string(), text.as_bytes().to_vec())]);
        assert!(check_build_script(&with(template), Some(want)).is_ok());
        assert!(check_build_script(&with(&format!("{template} ")), Some(want)).is_err());
        assert!(check_build_script(&BTreeMap::new(), Some(want)).is_err());
        assert!(check_build_script(&BTreeMap::new(), None).is_ok());
    }

    /// Every kind of failure in `partial_calls.py`'s report counts.
    #[test]
    fn each_kind_of_function_failure_counts() {
        let clean = json!({"calls": 4, "same": 4, "different": 0, "core_failed": 0});
        assert_eq!(function_failures(&clean), 0);
        assert_eq!(function_failures(&json!({"different": 2})), 2);
        assert_eq!(function_failures(&json!({"core_failed": 3})), 3);
        assert_eq!(function_failures(&json!({"args_changed": 1})), 1);
        // Shown, not failed: a core going back for an int the arguments or
        // the value already put beyond i64, and values of another type
        // that never reached the core, on every call.
        assert_eq!(
            function_failures(&json!({"calls": 2, "core_int_range": 1, "fallbacks": {"type": 2}})),
            0
        );
        assert_eq!(
            function_failures(&json!({"error": "main import: SystemExit: 0"})),
            1
        );
    }

    /// A method's entry names its record the way the rules write it: its
    /// own object (or class) first and of that record, its id and core path
    /// under the record, a record of the plan. Each entry changed alone is
    /// refused before anything reaches Rust (stage 5A-py2).
    #[test]
    fn a_method_entry_is_checked_against_its_record() {
        let param = |name: &str, kind: &str, owned: &str, pass: &str| json!({"name": name, "kind": kind, "owned": owned, "pass": pass});
        let point = "partial_core::geom::Point";
        let method = |id: &str, name: &str, kind: &str, params: Value| {
            json!({
                "id": id, "file": "geom.py", "name": name, "extension": "_rustport_geom",
                "rust_path": format!("{point}::{name}"), "params": params,
                "returns": "f64", "throws": false, "owner": "geom.py:Point", "kind": kind,
            })
        };
        let plan = json!({
            "schema_version": 3, "lang": "python",
            "selected": ["geom.py:Point.dist2"], "bundle": ["geom.py:Point.dist2"],
            "functions": [method(
                "geom.py:Point.dist2", "dist2", "method",
                json!([param("self", "receiver", point, "ref"), param("other", "positional", point, "ref")]),
            )],
            "records": [{
                "id": "geom.py:Point", "file": "geom.py", "name": "Point",
                "python_type": "geom.Point", "rust_path": point, "kind": "dataclass",
                "fields": [
                    {"name": "x", "rust_name": "x", "owned": "f64"},
                    {"name": "y", "rust_name": "y", "owned": "f64"},
                ],
            }],
        });
        let check = |plan: &Value| validate(&serde_json::from_value::<Plan>(plan.clone()).unwrap());
        assert!(check(&plan).is_ok(), "{:?}", check(&plan).err());
        let changed = |at: &str, value: Value| {
            let mut plan = plan.clone();
            *plan.pointer_mut(at).unwrap() = value;
            plan
        };
        for (what, bad) in [
            (
                "a method as a function",
                changed("/functions/0/kind", json!("function")),
            ),
            (
                "a class method with self",
                changed("/functions/0/kind", json!("class")),
            ),
            (
                "a method of no record",
                changed("/functions/0/owner", json!("geom.py:Cloud")),
            ),
            (
                "another class's id",
                changed("/functions/0/id", json!("geom.py:Line.dist2")),
            ),
            (
                "a path outside the record",
                changed("/functions/0/rust_path", json!("partial_core::geom::dist2")),
            ),
            (
                "self of another type",
                changed("/functions/0/params/0/owned", json!("f64")),
            ),
            (
                "self as an argument",
                changed("/functions/0/params/0/kind", json!("positional")),
            ),
            (
                "a static method with self",
                changed("/functions/0/kind", json!("static")),
            ),
        ] {
            let err = check(&bad).expect_err(what);
            assert!(
                err.to_string()
                    .contains("함수 항목이 규칙이 쓰는 모양이 아닙니다"),
                "{what}: {err}"
            );
        }
    }

    /// Issue #233: each file's extension module is the one the rules give
    /// it among the files of the plan. One module for two files, or a
    /// number where none is needed, is refused, and the linking code takes
    /// the names of the plan: none for a file that only defines records.
    #[test]
    fn a_plan_gives_each_file_the_extension_of_the_rules() {
        let function = |file: &str, extension: &str| {
            json!({
                "id": format!("{file}:rate"), "file": file, "name": "rate",
                "extension": extension, "rust_path": "partial_core::m::rate",
                "params": [], "returns": "i64", "throws": false,
            })
        };
        let plan = |functions: &[(&str, &str)]| -> Plan {
            let functions: Vec<Value> = functions.iter().map(|(f, e)| function(f, e)).collect();
            serde_json::from_value(json!({
                "schema_version": 3, "lang": "python", "selected": [], "bundle": [],
                "functions": functions,
                "records": [{
                    "id": "geom.py:Point", "file": "geom.py", "name": "Point",
                    "python_type": "geom.Point", "rust_path": "partial_core::geom::Point",
                    "kind": "dataclass",
                    "fields": [{"name": "x", "rust_name": "x", "owned": "f64"}],
                }],
            }))
            .unwrap()
        };
        let good = plan(&[("a_b.py", "_rustport_a_b2"), ("a/b.py", "_rustport_a_b")]);
        assert!(validate(&good).is_ok(), "{:?}", validate(&good).err());
        let linked: Vec<(String, Option<String>)> = good
            .link_modules()
            .into_iter()
            .map(|m| (m.file, m.extension))
            .collect();
        assert_eq!(
            linked,
            [
                ("a_b.py".to_string(), Some("_rustport_a_b2".to_string())),
                ("a/b.py".to_string(), Some("_rustport_a_b".to_string())),
                ("geom.py".to_string(), None),
            ]
        );
        for (functions, id) in [
            (
                vec![("a_b.py", "_rustport_a_b"), ("a/b.py", "_rustport_a_b")],
                "a_b.py:rate",
            ),
            (
                vec![("a_b.py", "_rustport_a_b"), ("a/b.py", "_rustport_a_b2")],
                "a_b.py:rate",
            ),
            (vec![("a_b.py", "_rustport_a_b2")], "a_b.py:rate"),
        ] {
            let err = validate(&plan(&functions)).expect_err(id).to_string();
            assert!(
                err.ends_with(&format!("함수 항목이 규칙이 쓰는 모양이 아닙니다: {id}")),
                "{functions:?}: {err}"
            );
        }
    }

    /// The report goes into the partial folder as a new file. Written with
    /// `fs::write`, it went through a link under its name, so a partial
    /// folder from someone else could overwrite a file of the user's with
    /// the report (the kind of issue #191).
    #[test]
    fn the_report_is_written_through_no_link() {
        let dir = tempfile::tempdir().unwrap();
        let partial = dir.path().join("partial");
        fs::create_dir(&partial).unwrap();
        let victim = dir.path().join("victim");
        fs::write(&victim, "KEEP").unwrap();
        let path = partial.join(REPORT_FILE);
        std::os::unix::fs::symlink(&victim, &path).unwrap();
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/python/dupfind");
        let sample = sample::load(&folder).unwrap();
        let options = PartialCompareOptions {
            sample: folder,
            partial,
            json: true,
            target_dir: None,
            no_sandbox: false,
        };
        // No case and no function: only the writing is looked at.
        report(&options, &sample, &[], &BTreeMap::new(), &[], &[], "", None).unwrap();
        assert_eq!(fs::read_to_string(&victim).unwrap(), "KEEP");
        assert!(fs::symlink_metadata(&path).unwrap().is_file());
        let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["sample"], json!(sample.name));
        assert_eq!(written["passed"], 0);
    }
}
