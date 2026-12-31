# rustport

[English](README.md) | [简体中文](README.zh-CN.md) | [한국어](README.ko.md) | [日本語](README.ja.md)

[![CI](https://github.com/seongj-un/rustport/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/seongj-un/rustport/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

rustport converts Python, TypeScript, C and Go programs to Rust, then runs the result against the original to check that both behave the same.

It is at version 0.1.0 and runs on Linux only. Read [What has been checked](#what-has-been-checked) before you rely on it.

## How it works

1. **Rules build the skeleton.** A frontend for each language reads the source, and fixed rules write the Rust types, structs and function signatures.
2. **A model fills in the bodies.** Claude, called through the `claude` CLI, writes the function bodies that the rules cannot.
3. **The original decides.** rustport builds the crate and runs it with the same inputs as the original. Stdout, stderr, the exit code and the output files must match. Compile errors and differences go back to the model, for at most 40 model calls per conversion.
4. **It stops when it knows it cannot match.** If the program reads the current time or starts a goroutine, for example, rustport stops before it calls the model and tells you why.

You can also move only the functions you pick. This is called a partial conversion: the rest of the program stays in its own language and calls the Rust code.

## What has been checked

These are the samples in this repository, with the number of cases where the Rust version matched the original. CI checks them without calling a model.

| Language | Whole program | Partial |
|---|---|---|
| TypeScript | `samples/ts/ledger` 19/19 | `samples/ts/namematch` 14/14 |
| Python | `samples/python/csvsum` 17/17 | `samples/python/dupfind` 15/15, `samples/python/depots` 12/12 |
| C | `samples/c/wordstat` 17/17 | `samples/c/blockpack` 14/14 |
| Go | `samples/go/invstock` 31/31 | not supported |

**On this version a live model has filled only three partial conversions, all samples of this repository.** No whole program has been converted with a live model on it. The numbers mean the following.

- **Whole program:** CI replays answers that Claude gave in December 2026 (`tests/replay/`). Nobody edited the converted code. The rules and prompts have changed since then, and how well a model converts other programs with this version has not been tested.
- **Partial:** the function bodies are Rust written by hand (`reference-partial/`). The numbers show that the code joining the two languages works. They do not show that a model can write the bodies.
- **Java:** `convert` takes a Java program too, as a whole only. Its function bodies have been filled only with answers written by hand (`tests/convert_java.rs`), never by a live model. `samples/java/tabbook` still stops at a `split` that needs a regular expression.
- **Partial with a model:** on December 31, 2026 a live model (`sonnet`) filled the first three functions that `suggest` lists for `samples/python/dupfind`, `samples/ts/namematch` and `samples/c/blockpack`, one run each. All three were accepted (15/15, 14/14 and 14/14 cases, 4 model calls in total), and CI replays the recorded answers (`tests/replay/partial-*`). How well this works on other programs has not been tested.

Not supported yet:

- `flag.NewFlagSet`, `flag.Value` and `cmp.Or` in Go ([#104](https://github.com/seongj-un/rustport/issues/104)).

The goal for v1 is to convert a small command-line program that uses only the standard library, as a whole, into one that behaves the same. The [documents](#documents) list the syntax and library functions each language supports.

## Requirements

- Linux on x86_64 or aarch64. The sandbox needs Landlock ABI 3 or later (Linux 6.2 or later, with Landlock enabled). Without it, `convert` and `suggest` refuse to run, `compare` refuses a converted crate, and `record` runs the original outside the sandbox after a warning.
- Rust, with a C linker (`cc`). CI uses 1.100.0, the version the recorded answers were made with. Another version may report new compile errors and stop a replay.
- The tools of the language you convert, on your `PATH`:

| Language | Tools |
|---|---|
| TypeScript | `node` 22.18 or later, `npm` |
| Python | `python3` 3.12 or later |
| C | `cc`, and `clang-18` or `clang` |
| Go | `go` 1.27 |
| Java | `java` and `javac` 17 or later |

- For a conversion with a live model, the `claude` CLI, logged in with a Claude subscription.

## Try it without a model

Run these from the root of the repository. They use the Python sample, so you need only Rust, `cc`, Python and an internet connection to download crates. The command output is in Korean for now. In the output of `compare`, the line that starts with `결과:` (result) gives the number of cases that passed. The exit code is 0 when every case passes.

```sh
git clone https://github.com/seongj-un/rustport.git
cd rustport
cargo build --locked

# Convert the sample with the recorded answers, then compare it with the original
target/debug/rustport convert samples/python/csvsum --out /tmp/csvsum-rs \
    --replay tests/replay/py-csvsum --target-dir target/convert
target/debug/rustport compare samples/python/csvsum --rust /tmp/csvsum-rs --target-dir target/convert
```

The other languages work the same way:

| Sample | `--replay` folder | Before you start |
|---|---|---|
| `samples/ts/ledger` | `tests/replay/ts-ledger` | `npm ci --prefix frontends/ts` |
| `samples/c/wordstat` | `tests/replay/c-wordstat` | If c2rust is installed, set `RUSTPORT_C2RUST=/nonexistent/c2rust-transpile`. The answers were recorded without it. |
| `samples/go/invstock` | `tests/replay/go-invstock` | |

A partial conversion takes four steps. `suggest` ranks the functions worth moving, `convert --partial` writes the crates, `cp` puts in the bodies written by hand, and `compare --partial` checks the result:

```sh
target/debug/rustport suggest samples/python/dupfind --out /tmp/dupfind-suggest.json
target/debug/rustport convert samples/python/dupfind --skeleton-only --out /tmp/dupfind-partial \
    --partial samples/python/dupfind/reference-partial/rustport-partial.toml --target-dir target/partial
cp samples/python/dupfind/reference-partial/core/src/textcore.rs /tmp/dupfind-partial/core/src/
target/debug/rustport compare samples/python/dupfind --partial /tmp/dupfind-partial --target-dir target/partial
```

## Convert your own program

> A conversion with a live model sends your source code to Claude and uses your subscription's quota. When a case fails, data from it is sent too: its arguments, environment variables, stdin, input file names, and the expected and actual output. A partial conversion also sends the arguments and results of function calls that failed or differed, which can include the contents of input files. Do not put secrets or private data in a case.

Put the source in a folder named `src/`. To have the behavior checked, add a `sample.toml` and at least one case:

```
wordcount/
  sample.toml
  src/main.py
  cases/basic/case.toml
  cases/basic/input/notes.txt
```

```toml
# sample.toml
name = "wordcount"
lang = "python"
description = "Counts the words in a file"

[original]
run = ["python3", "-B", "{src}/main.py"]

[rust]
bin = "wordcount"
```

```toml
# cases/basic/case.toml
args = ["notes.txt"]
```

For another language, change `lang`, copy the `[original]` section from a sample in `samples/`, and change the file names in it. TypeScript also needs `npm ci --prefix frontends/ts` once.

Record what the original does, then convert:

```sh
target/debug/rustport record wordcount
target/debug/rustport convert wordcount --out wordcount-rs
```

Without a `sample.toml`, rustport checks only that the Rust code builds. The new crate comes with `rustport-report.json`, which says who wrote each function (the rules or the model), which cases passed, and what may differ from the original.

| Command | What it does | Calls a model |
|---|---|---|
| `record <sample>` | Runs the original and saves its results | no |
| `compare <sample> --rust <crate>` | Runs a crate and compares it with the saved results | no |
| `convert <project> --out <folder>` | Converts the whole program | yes |
| `convert <project> --out <folder> --skeleton-only` | Writes only the types and signatures | no |
| `suggest <project>` | Ranks the functions worth moving (not Go or Java) | no |
| `convert <sample> --partial <functions> --out <folder>` | Moves only those functions (not Go or Java) | yes |

Exit codes: 0 when everything passed, 1 for a difference, a failed run or an unfinished conversion, 2 for wrong usage or a missing sandbox. `rustport --help` lists every option.

## Safety

rustport builds and runs code that a model wrote. Builds and runs are confined by Landlock (files, TCP), seccomp (sockets) and resource limits, and each crate is checked before it is built. `convert` has no option to turn this off. The sandbox does not cover a converted program that you run yourself.

Some risks remain, and [docs/sandbox.md](docs/sandbox.md) lists them. A sample's `sample.toml` can run any command, so treat a sample from someone else like a program from someone else. To report a vulnerability, see [SECURITY.md](SECURITY.md).

## Documents

The documents are in Korean for now.

- Whole program: [common steps, options, report and TypeScript](docs/convert.md), [Python](docs/convert-python.md), [C](docs/convert-c.md), [Go](docs/convert-go.md), [Java](docs/convert-java.md)
- Partial: [common steps and Python](docs/partial.md), [TypeScript](docs/partial-ts.md), [C](docs/partial-c.md)
- [Sample format and comparison rules](docs/samples.md)
- [Sandbox](docs/sandbox.md)
- [Intermediate representation](docs/ir.md)

## Contributing

Bug reports and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) explains the setup, the checks and where to send a pull request.

## License

[MIT](LICENSE)
