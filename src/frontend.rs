//! Language frontends: programs that read a project's sources and write the
//! intermediate representation ([`crate::ir`]). The TypeScript frontend is
//! `frontends/ts/extract.mjs`, run with Node and the pinned TypeScript
//! compiler (`frontends/ts/package-lock.json`).
//!
//! A frontend only reads: it gets the source folder and nothing else, runs
//! confined when the kernel offers Landlock (read access to the source
//! folder, the frontend and its runtime; write access to an empty temporary
//! folder), with the build resource limits and a clean environment.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::Error;
use crate::exec::{self, Env, Jail, Spec, Stdin};
use crate::fsutil::temp_dir;
use crate::ir::Program;
use crate::sandbox::{self, Isolation, Limits, Policy, Support};
use crate::text::{show_path, tail_lines};

/// Time a frontend may take on one project.
const FRONTEND_TIMEOUT: Duration = Duration::from_secs(300);
/// Largest intermediate representation read.
const FRONTEND_OUTPUT_CAP: usize = 64 * 1024 * 1024;
/// Lines of frontend errors shown.
const FRONTEND_LOG_LINES: usize = 40;

/// Where the TypeScript frontend lives: `RUSTPORT_TS_FRONTEND` when set (an
/// absolute path), else `frontends/ts` of this source tree.
pub fn ts_frontend_dir() -> PathBuf {
    std::env::var_os("RUSTPORT_TS_FRONTEND")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("frontends/ts"))
}

/// Reads the TypeScript project in `src` into the intermediate
/// representation.
pub fn extract_ts(src: &Path) -> Result<Program, Error> {
    let frontend = ts_frontend_dir();
    let script = frontend.join("extract.mjs");
    if !frontend
        .join("node_modules/typescript/package.json")
        .is_file()
    {
        return Err(Error::failed(format!(
            "TypeScript 프런트엔드가 설치되지 않았습니다. 먼저 `npm ci --prefix {}`를 실행하세요",
            show_path(&frontend)
        )));
    }
    let src = src.canonicalize().map_err(|e| {
        Error::usage(format!(
            "소스 폴더를 열지 못했습니다: {}: {e}",
            show_path(src)
        ))
    })?;
    let isolation = match sandbox::support() {
        Support::Landlock { abi } => Isolation::Confined { abi: *abi },
        // The frontend is rustport's own code and only parses: without
        // Landlock it runs with the limits and the clean environment only.
        Support::Missing(_) => Isolation::Off,
    };
    let work = temp_dir("rustport-frontend-")
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    let home = work.path().join("home");
    let tmp = work.path().join("tmp");
    for dir in [&home, &tmp] {
        fs::create_dir(dir)
            .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    }
    let path_var = sandbox::host_path();
    let mut policy = Policy::base(Some(&path_var));
    policy.program(Some(&path_var), "node".as_ref());
    policy.read(&frontend);
    policy.read(&src);
    let confine = Jail::new(isolation, policy)
        .confine(&[work.path()])
        .map_err(|e| Error::failed(e.to_string()))?;
    let argv: Vec<OsString> = vec![
        "node".into(),
        "--disable-warning=ExperimentalWarning".into(),
        script.into(),
        src.clone().into(),
    ];
    let spec = Spec {
        argv,
        cwd: work.path().to_path_buf(),
        env: Env::Clean(exec::case_env(&home, &tmp, &BTreeMap::new())),
        stdin: Stdin::Null,
        timeout: FRONTEND_TIMEOUT,
        output_cap: FRONTEND_OUTPUT_CAP,
        limits: Some(Limits::BUILD),
        confine,
    };
    let output = exec::run(&spec)
        .map_err(|e| Error::failed(format!("TypeScript 프런트엔드가 끝나지 않았습니다: {e}")))?;
    if !output.status.success() {
        return Err(Error::failed(format!(
            "TypeScript 프런트엔드가 소스를 읽지 못했습니다(종료 코드 {}): {}",
            exec::describe_status(&output.status),
            show_path(&src)
        ))
        .with_log(tail_lines(&output.stderr, FRONTEND_LOG_LINES)));
    }
    let text = String::from_utf8(output.stdout)
        .map_err(|_| Error::failed("TypeScript 프런트엔드의 출력이 UTF-8이 아닙니다"))?;
    Program::from_json(&text).map_err(|e| Error::failed(e.to_string()))
}
