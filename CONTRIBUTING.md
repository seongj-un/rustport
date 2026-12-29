# Contributing to rustport

Thank you for helping. Issues and pull requests are welcome in English or Korean.

## Report a bug

Open an [issue](https://github.com/seongj-un/rustport/issues/new). The most useful report has the smallest program that shows the problem, and:

- the command you ran and its output
- what the original printed and what the Rust version printed, if they differ
- the commit of rustport (`git rev-parse HEAD`), your kernel version (`uname -r`) and the version of the language's tool (`python3 --version`, `node --version`, ...)

`rustport-report.json` helps too, but it can contain parts of your source code. Remove anything private first. Report security problems as [SECURITY.md](SECURITY.md) describes, not in an issue.

## Suggest a change

For a small fix, send a pull request. For a new language feature, a new library function or a change to the rules, open an issue first so we can agree on the behavior.

One principle decides most questions: **rustport must not be wrong without saying so.** When it cannot match the original, it stops and gives the reason. A change that converts more programs but lets some of them differ without a message will not be merged.

## Set up

You need Linux with Landlock ABI 3 or later (Linux 6.2 or later). On macOS or Windows, use a Linux virtual machine. The tests cover every language, so install all of these:

- Rust 1.100.0 with `rustfmt` and `clippy`
- Node.js 22.18 or later, with `npm`
- Python 3.12 or later
- `cc` and `clang-18`
- Go 1.27 (CI uses 1.27.5)
- JDK 25 (CI uses Temurin 25.0.5.1), with `java` and `javac` on your `PATH`
- Kotlin 2.5.0, with `kotlinc` on your `PATH` (unpack `kotlin-compiler-2.5.0.zip` from the [release](https://github.com/JetBrains/kotlin/releases/tag/v2.5.0))

To send a pull request, fork the repository first. In the fork form, clear "Copy the `main` branch only", because you need `staging` too. Then use the address of your fork below.

```sh
git clone https://github.com/seongj-un/rustport.git
cd rustport
git switch staging
npm ci --prefix frontends/ts
cargo build --locked
```

## Where things are

| Path | What it holds |
|---|---|
| `frontends/`, `src/frontend_c/` | Read the source of each language |
| `src/ir.rs` | The intermediate representation the frontends produce ([docs/ir.md](docs/ir.md)) |
| `src/skeleton/` | The rules, and the runtime files copied into converted crates |
| `src/fill/`, `src/llm.rs` | Prompts, checks on the model's answers, and the model backends |
| `src/partial/` | Partial conversion |
| `src/sandbox/`, `src/exec.rs`, `src/crate_check.rs` | The sandbox, running programs, and the check before a build |
| `samples/` | Sample programs with their cases |
| `tests/replay/` | Recorded model answers |

## Make the change

- Branch from `staging` and open the pull request against `staging`. `main` only receives a `staging` that has passed its checks. [CLAUDE.md](CLAUDE.md) has the rules for merging (in Korean).
- Keep one topic per pull request.
- Add a test that fails without your change. For a bug, that is usually the smallest program that showed it.
- Update the document in `docs/` when the behavior it describes changes. The documents are in Korean. If you do not write Korean, describe the change in the pull request and we will update the document.

Some files need extra care:

- **Child processes:** start them with `exec::run`, never with `std::process::Command`. Clippy rejects the latter, because `exec::run` cleans up processes left behind.
- **`cases/*/expected/`:** do not edit these by hand. `rustport record <sample>` writes them.
- **`tests/replay/`:** do not edit these by hand. Each recording belongs to one exact prompt, so a change to a prompt, a rule or a runtime file can make it stop matching. If a replay fails with "녹화된 응답이 없습니다" (no recorded answer), say so in the pull request. Making a new recording calls a live model, and the maintainer can do that.
- **New samples:** follow the steps in [docs/samples.md](docs/samples.md#새-샘플-추가-순서).

## Check it

Run these before you open the pull request:

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

If you changed Rust code under `samples/`, check its format too:

```sh
find samples \( -path '*/reference-rust/src/*.rs' -o -path '*/reference-partial/core/src/*.rs' \) -print0 \
    | xargs -0 rustfmt --edition 2021 --check
```

The full test run takes a while. While you work, run only the tests you need, for example `cargo test --locked --test frontend_py`. The tests in `tests/sandbox.rs` fail when Landlock is missing. They are never skipped.

No test calls a live model. CI runs the same checks, then converts and compares the samples. If this is your first contribution, a maintainer has to approve the CI run.

## Commit messages

Write them in English, starting with a type and a short description in lower case:

```
fix: stop before the model where a C program starts a thread
```

The common types are `fix`, `feat`, `docs`, `test` and `ci`.

In the pull request, say what changes, why, and what you ran to check it. Mention the issue with `Refs #123`. The maintainer closes it when `staging` goes into `main`, because GitHub does not close issues for a merge into `staging`.

## License

By contributing, you agree that your work is released under the [MIT License](LICENSE).
