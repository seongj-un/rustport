# rustport

[English](README.md) | [简体中文](README.zh-CN.md) | [한국어](README.ko.md) | [日本語](README.ja.md)

[![CI](https://github.com/seongj-un/rustport/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/seongj-un/rustport/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

rustport 把 Python、TypeScript、C 和 Go 程序转换成 Rust，然后与原程序对照运行，检查两者的行为是否一致。

当前版本为 0.1.0，只能在 Linux 上运行。正式使用前，请先阅读[已验证的范围](#已验证的范围)。

## 工作原理

1. **规则生成骨架。** 每种语言都有对应的前端读取源码，再由固定规则写出 Rust 的类型、结构体和函数签名。
2. **模型填写函数体。** 规则写不出的函数体由 Claude 编写，通过 `claude` CLI 调用。
3. **以原程序为准。** rustport 构建 crate，并用与原程序相同的输入运行。stdout、stderr、退出码和输出文件必须全部一致。编译错误和不一致的结果会交给模型修改，每次转换最多调用模型 40 次。
4. **确定无法保持一致时停止。** 例如，程序读取当前时间或启动 goroutine 时，rustport 会在调用模型之前停止，并说明原因。

也可以只转换选定的函数，这称为部分转换。其余代码保留原来的语言，并调用 Rust 代码。

## 已验证的范围

下表是本仓库的示例中，Rust 版本与原程序结果一致的用例数。CI 会检查这些结果，不调用模型。

| 语言 | 整体转换 | 部分转换 |
|---|---|---|
| TypeScript | `samples/ts/ledger` 19/19 | `samples/ts/namematch` 14/14 |
| Python | `samples/python/csvsum` 17/17 | `samples/python/dupfind` 15/15，`samples/python/depots` 12/12 |
| C | `samples/c/wordstat` 17/17 | `samples/c/blockpack` 14/14 |
| Go | `samples/go/invstock` 31/31 | 不支持 |

**在当前版本上，真实模型只完成过本仓库三个样例的部分转换。** 还没有在当前版本上用真实模型转换过整个程序。这些数字的含义如下。

- **整体转换：** CI 重放 Claude 在 2026 年 12 月给出的回答（`tests/replay/`）。转换后的代码没有经过人工修改。此后规则和提示词有过改动，当前版本下模型转换其他程序的效果尚未测试。
- **部分转换：** 函数体是人工编写的 Rust（`reference-partial/`）。这些数字说明连接两种语言的代码能正常工作，并不代表模型能写出函数体。
- **Java：** `convert` 也接受 Java 程序，但只能整体转换。函数体只用手写的答案填写过（`tests/convert_java.rs`），从未用真实模型填写过。`samples/java/tabbook` 仍会停在需要正则表达式的 `split` 上。
- **由模型填写的部分转换：** 2026 年 12 月 31 日，真实模型（`sonnet`）在 `samples/python/dupfind`、`samples/ts/namematch` 和 `samples/c/blockpack` 上各运行一次，填写了 `suggest` 排在最前的三个函数。三次都被接受（用例 15/15、14/14、14/14，模型调用共 4 次），CI 会重放录制的回答（`tests/replay/partial-*`）。在其他程序上的效果尚未测试。

尚不支持：

- Go 的 `flag.NewFlagSet`、`flag.Value` 和 `cmp.Or`（[#104](https://github.com/seongj-un/rustport/issues/104)）。

v1 的目标是：把只使用标准库的小型命令行程序整体转换，并让结果与原程序行为一致。各语言支持的语法和库函数见[文档](#文档)。

## 环境要求

- Linux（x86_64 或 aarch64）。沙箱需要 Landlock ABI 3 或更高版本（Linux 6.2 或更高版本，且已启用 Landlock）。否则 `convert` 和 `suggest` 会拒绝运行，`compare` 会拒绝转换后的 crate，而 `record` 会在给出警告后不经沙箱直接运行原程序。
- Rust，以及 C 链接器（`cc`）。CI 使用 Rust 1.100.0，也就是录制回答时的版本。其他版本可能报出新的编译错误，使重放中断。
- 所转换语言的工具，需要在 `PATH` 中：

| 语言 | 工具 |
|---|---|
| TypeScript | `node` 22.18 或更高版本，`npm` |
| Python | `python3` 3.12 或更高版本 |
| C | `cc`，以及 `clang-18` 或 `clang` |
| Go | `go` 1.27 |
| Java | `java`、`javac` 17 或更高版本 |

- 用真实模型转换时，需要已用 Claude 订阅登录的 `claude` CLI。

## 不调用模型试一试

在仓库根目录运行。这里使用 Python 示例，只需要 Rust、`cc`、Python，以及用于下载 crate 的网络连接。命令的输出目前是韩语。在 `compare` 的输出中，以 `결과:`（结果）开头的一行会显示通过的用例数。全部通过时退出码为 0。

```sh
git clone https://github.com/seongj-un/rustport.git
cd rustport
cargo build --locked

# 用录制的回答转换示例，再与原程序比较
target/debug/rustport convert samples/python/csvsum --out /tmp/csvsum-rs \
    --replay tests/replay/py-csvsum --target-dir target/convert
target/debug/rustport compare samples/python/csvsum --rust /tmp/csvsum-rs --target-dir target/convert
```

其他语言的用法相同：

| 示例 | `--replay` 文件夹 | 事先准备 |
|---|---|---|
| `samples/ts/ledger` | `tests/replay/ts-ledger` | `npm ci --prefix frontends/ts` |
| `samples/c/wordstat` | `tests/replay/c-wordstat` | 如果安装了 c2rust，请设置 `RUSTPORT_C2RUST=/nonexistent/c2rust-transpile`，因为录制时没有使用它。 |
| `samples/go/invstock` | `tests/replay/go-invstock` | |

部分转换分四步：`suggest` 推荐值得转换的函数，`convert --partial` 生成 crate，`cp` 放入人工编写的函数体，`compare --partial` 检查结果。

```sh
target/debug/rustport suggest samples/python/dupfind --out /tmp/dupfind-suggest.json
target/debug/rustport convert samples/python/dupfind --skeleton-only --out /tmp/dupfind-partial \
    --partial samples/python/dupfind/reference-partial/rustport-partial.toml --target-dir target/partial
cp samples/python/dupfind/reference-partial/core/src/textcore.rs /tmp/dupfind-partial/core/src/
target/debug/rustport compare samples/python/dupfind --partial /tmp/dupfind-partial --target-dir target/partial
```

## 转换自己的程序

> 用真实模型转换时，源码会发送给 Claude，并消耗订阅额度。如果有用例失败，该用例的参数、环境变量、stdin、输入文件名，以及预期输出和实际输出也会一并发送。部分转换还会发送失败或结果不一致的函数调用的参数和结果，其中可能包含输入文件的内容。请不要在用例中放入密钥或个人信息。

把源码放进名为 `src/` 的文件夹。如果还要检查行为，请添加 `sample.toml` 和至少一个用例：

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
description = "统计文件中的单词数"

[original]
run = ["python3", "-B", "{src}/main.py"]

[rust]
bin = "wordcount"
```

```toml
# cases/basic/case.toml
args = ["notes.txt"]
```

其他语言请修改 `lang`，复制 `samples/` 中示例的 `[original]` 部分，并修改其中的文件名。TypeScript 还需要运行一次 `npm ci --prefix frontends/ts`。

先记录原程序的结果，再转换：

```sh
target/debug/rustport record wordcount
target/debug/rustport convert wordcount --out wordcount-rs
```

没有 `sample.toml` 时，rustport 只检查 Rust 代码能否构建。新的 crate 附带 `rustport-report.json`，其中写明每个函数由规则还是模型编写、哪些用例通过，以及哪些地方可能与原程序不同。

| 命令 | 作用 | 调用模型 |
|---|---|---|
| `record <示例>` | 运行原程序并保存结果 | 否 |
| `compare <示例> --rust <crate>` | 运行 crate，并与保存的结果比较 | 否 |
| `convert <项目> --out <文件夹>` | 转换整个程序 | 是 |
| `convert <项目> --out <文件夹> --skeleton-only` | 只写类型和签名 | 否 |
| `suggest <项目>` | 推荐值得转换的函数（不支持 Go 和 Java） | 否 |
| `convert <示例> --partial <函数> --out <文件夹>` | 只转换选定的函数（不支持 Go 和 Java） | 是 |

退出码：全部通过为 0，结果不同、运行失败或转换未完成为 1，用法错误或沙箱不可用为 2。所有选项见 `rustport --help`。

## 安全

rustport 会构建并运行模型编写的代码。构建和运行都受 Landlock（文件、TCP）、seccomp（套接字）和资源上限的限制，每个 crate 在构建前还会接受检查。`convert` 没有关闭沙箱的选项。自行运行转换后的程序时，不受沙箱保护。

仍然存在的风险列在 [docs/sandbox.md](docs/sandbox.md) 中。示例的 `sample.toml` 可以运行任何命令，所以请像对待他人的程序一样对待他人提供的示例。报告漏洞的方法见 [SECURITY.md](SECURITY.md)。

## 文档

文档目前只有韩语版。

- 整体转换：[通用流程、选项、报告和 TypeScript](docs/convert.md)、[Python](docs/convert-python.md)、[C](docs/convert-c.md)、[Go](docs/convert-go.md)、[Java](docs/convert-java.md)
- 部分转换：[通用流程和 Python](docs/partial.md)、[TypeScript](docs/partial-ts.md)、[C](docs/partial-c.md)
- [示例格式和判定规则](docs/samples.md)
- [沙箱](docs/sandbox.md)
- [中间表示](docs/ir.md)

## 参与贡献

欢迎提交问题报告和 pull request。开发环境、检查方法和 pull request 的目标分支见 [CONTRIBUTING.md](CONTRIBUTING.md)（英文）。issue 和 pull request 请使用英语或韩语。

## 许可证

[MIT](LICENSE)
