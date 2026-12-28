# Security policy

## Report a vulnerability

Please do not open a public issue. Use [private vulnerability reporting](https://github.com/seongj-un/rustport/security/advisories/new) on GitHub, in English or Korean. Only you and the maintainer can see the report.

Include the commit of rustport, your kernel version (`uname -r`), and the steps or files that show the problem. This is a small project, so there is no promised response time.

Fixes go into the latest code. Older versions do not get separate fixes.

## What counts

rustport builds and runs code it does not trust, including Rust code written by a model. These are vulnerabilities:

- a converted crate or a sandboxed program that reads or writes files, uses the network, or affects other processes in a way [docs/sandbox.md](docs/sandbox.md) says is blocked
- a crate that gets past the check before the build, for example with a build script or a dependency that is not on the allowed list
- source code from outside the project's `src/` that ends up in a prompt, a recording or a converted crate
- a converted program that writes a file with wider permissions than the original, without a message

These are known and not vulnerabilities:

- the limits listed in [docs/sandbox.md](docs/sandbox.md#남은-위험)
- anything run with `--no-sandbox`
- a `sample.toml` that runs a harmful command. A sample can run any command, so treat one from someone else like a program from someone else.
- source code in `src/` and data from failing cases being sent to Claude when you convert with a live model. The data is the arguments, environment variables, stdin, input file names and output of the case, and in a partial conversion also the arguments and results of function calls.
- a converted program that gives a file wider permissions than the original in code that no case runs, when rustport cannot work out the permissions from the source, for example because they come in as a parameter
