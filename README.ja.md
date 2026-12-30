# rustport

[English](README.md) | [简体中文](README.zh-CN.md) | [한국어](README.ko.md) | [日本語](README.ja.md)

[![CI](https://github.com/seongj-un/rustport/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/seongj-un/rustport/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

rustport は Python、TypeScript、C、Go のプログラムを Rust に変換し、元のプログラムと実行結果を比べて、同じ動作をするか確認するツールです。

現在のバージョンは 0.1.0 で、Linux でのみ動作します。実際に使う前に[確認できている範囲](#確認できている範囲)をお読みください。

## 仕組み

1. **ルールが骨組みを作ります。** 言語ごとのフロントエンドがソースを読み、決まったルールが Rust の型、構造体、関数シグネチャを書きます。
2. **モデルが本体を書きます。** ルールでは書けない関数の本体は、`claude` CLI 経由で呼び出した Claude が書きます。
3. **元のプログラムを基準に判定します。** クレートをビルドし、元のプログラムと同じ入力で実行します。stdout、stderr、終了コード、出力ファイルがすべて一致しなければなりません。コンパイルエラーや結果の違いはモデルに返して修正させます。モデルの呼び出しは 1 回の変換につき最大 40 回です。
4. **同じ動作にできないと分かれば停止します。** たとえば現在時刻を読むプログラムや goroutine を起動するプログラムでは、モデルを呼び出す前に停止し、理由を表示します。

選んだ関数だけを変換することもできます。これを部分変換と呼びます。残りのコードは元の言語のままで、Rust のコードを呼び出します。

## 確認できている範囲

次の表は、このリポジトリのサンプルで Rust 版の結果が元のプログラムと一致したケースの数です。CI がモデルを呼び出さずに確認しています。

| 言語 | 全体変換 | 部分変換 |
|---|---|---|
| TypeScript | `samples/ts/ledger` 19/19 | `samples/ts/namematch` 14/14 |
| Python | `samples/python/csvsum` 17/17 | `samples/python/dupfind` 15/15、`samples/python/depots` 12/12 |
| C | `samples/c/wordstat` 17/17 | `samples/c/blockpack` 14/14 |
| Go | `samples/go/invstock` 31/31 | 未対応 |

**このバージョンで実際のモデルを使ったのは、このリポジトリのサンプル 3 つの部分変換だけです。** プログラム全体の変換は、このバージョンでは実際のモデルでまだ行っていません。数字の意味は次のとおりです。

- **全体変換:** Claude が 2026 年 12 月に返した回答の記録（`tests/replay/`）を CI が再生した結果です。変換後のコードは人が修正していません。その後ルールとプロンプトが変わっており、現在のバージョンでモデルがほかのプログラムをどの程度変換できるかは試していません。
- **部分変換:** 関数の本体は人が書いた Rust です（`reference-partial/`）。2 つの言語をつなぐコードが正しく動くことを示す数字で、モデルが本体を書けることを示すものではありません。
- **Java:** `convert` は Java のプログラムも受け取りますが、変換できるのは全体だけです。関数の本体は手書きの回答で埋めて試しただけで（`tests/convert_java.rs`）、実際のモデルに書かせたことはまだありません。`samples/java/tabbook` は、正規表現が必要な `split` でまだ止まります。
- **モデルが本体を書く部分変換:** 2026 年 12 月 31 日に、実際のモデル（`sonnet`）が `samples/python/dupfind`、`samples/ts/namematch`、`samples/c/blockpack` で `suggest` が上位に挙げた関数を 3 つずつ、1 回ずつ書きました。3 つとも受け入れられ（ケースは 15/15、14/14、14/14、モデルの呼び出しは合計 4 回）、CI が記録した回答（`tests/replay/partial-*`）を再生します。ほかのプログラムでどの程度うまくいくかは試していません。

まだ対応していないもの:

- Go の `flag.NewFlagSet`、`flag.Value`、`cmp.Or`（[#104](https://github.com/seongj-un/rustport/issues/104)）

v1 の目標は、標準ライブラリだけを使う小さなコマンドラインプログラムを丸ごと変換し、元と同じ動作にすることです。言語ごとに対応している構文とライブラリ関数は[ドキュメント](#ドキュメント)にあります。

## 必要なもの

- Linux（x86_64 または aarch64）。サンドボックスに Landlock ABI 3 以降（Linux 6.2 以降、Landlock が有効であること）が必要です。ない場合、`convert` と `suggest` は実行を拒否し、`compare` は変換後のクレートを拒否します。`record` は警告を出したうえで、元のプログラムをサンドボックスなしで実行します。
- Rust と C リンカー（`cc`）。CI は回答を記録したときと同じ Rust 1.100.0 を使います。ほかのバージョンでは新しいコンパイルエラーが出て、再生が止まることがあります。
- 変換する言語のツール。`PATH` が通っている必要があります。

| 言語 | ツール |
|---|---|
| TypeScript | `node` 22.18 以降、`npm` |
| Python | `python3` 3.12 以降 |
| C | `cc`、および `clang-18` または `clang` |
| Go | `go` 1.27 |
| Java | `java`、`javac` 17 以降 |

- 実際のモデルで変換する場合は、Claude のサブスクリプションでログインした `claude` CLI

## モデルなしで試す

リポジトリのルートで実行します。Python のサンプルを使うので、必要なのは Rust、`cc`、Python と、クレートをダウンロードするためのインターネット接続だけです。コマンドの出力は今のところ韓国語です。`compare` の出力では、`결과:`（結果）で始まる行に合格したケースの数が表示されます。すべて合格すると終了コードは 0 です。

```sh
git clone https://github.com/seongj-un/rustport.git
cd rustport
cargo build --locked

# 記録した回答でサンプルを変換し、元のプログラムと比較
target/debug/rustport convert samples/python/csvsum --out /tmp/csvsum-rs \
    --replay tests/replay/py-csvsum --target-dir target/convert
target/debug/rustport compare samples/python/csvsum --rust /tmp/csvsum-rs --target-dir target/convert
```

ほかの言語も手順は同じです。

| サンプル | `--replay` のフォルダー | 事前の準備 |
|---|---|---|
| `samples/ts/ledger` | `tests/replay/ts-ledger` | `npm ci --prefix frontends/ts` |
| `samples/c/wordstat` | `tests/replay/c-wordstat` | c2rust がインストール済みなら `RUSTPORT_C2RUST=/nonexistent/c2rust-transpile` を設定します。c2rust なしで記録したためです。 |
| `samples/go/invstock` | `tests/replay/go-invstock` | |

部分変換は 4 段階です。`suggest` が変換に向く関数を提案し、`convert --partial` がクレートを作り、`cp` で人が書いた本体を入れ、`compare --partial` で結果を確認します。

```sh
target/debug/rustport suggest samples/python/dupfind --out /tmp/dupfind-suggest.json
target/debug/rustport convert samples/python/dupfind --skeleton-only --out /tmp/dupfind-partial \
    --partial samples/python/dupfind/reference-partial/rustport-partial.toml --target-dir target/partial
cp samples/python/dupfind/reference-partial/core/src/textcore.rs /tmp/dupfind-partial/core/src/
target/debug/rustport compare samples/python/dupfind --partial /tmp/dupfind-partial --target-dir target/partial
```

## 自分のプログラムを変換する

> 実際のモデルで変換すると、ソースコードが Claude に送信され、サブスクリプションの利用枠を消費します。ケースが失敗すると、そのケースの引数、環境変数、stdin、入力ファイル名、期待される出力と実際の出力も送信されます。部分変換では、失敗した、または結果が異なった関数呼び出しの引数と結果も送信されるため、入力ファイルの内容が含まれることがあります。ケースに秘密情報や個人情報を入れないでください。

ソースを `src/` フォルダーに置きます。動作も確認するには、`sample.toml` と 1 つ以上のケースを追加します。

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
description = "ファイルの単語数を数える"

[original]
run = ["python3", "-B", "{src}/main.py"]

[rust]
bin = "wordcount"
```

```toml
# cases/basic/case.toml
args = ["notes.txt"]
```

ほかの言語では、`lang` を変更し、`samples/` のサンプルから `[original]` の部分をコピーして、その中のファイル名を変えてください。TypeScript では `npm ci --prefix frontends/ts` も一度実行する必要があります。

元のプログラムの結果を記録してから変換します。

```sh
target/debug/rustport record wordcount
target/debug/rustport convert wordcount --out wordcount-rs
```

`sample.toml` がない場合は、Rust のコードがビルドできるかだけを確認します。新しいクレートには `rustport-report.json` が付きます。各関数をルールとモデルのどちらが書いたか、どのケースが合格したか、元と違う可能性がある点は何かが書かれています。

| コマンド | 内容 | モデルの呼び出し |
|---|---|---|
| `record <サンプル>` | 元のプログラムを実行して結果を保存 | なし |
| `compare <サンプル> --rust <クレート>` | クレートを実行し、保存した結果と比較 | なし |
| `convert <プロジェクト> --out <フォルダー>` | プログラム全体を変換 | あり |
| `convert <プロジェクト> --out <フォルダー> --skeleton-only` | 型とシグネチャだけを作成 | なし |
| `suggest <プロジェクト>` | 変換に向く関数を提案（Go と Java は未対応） | なし |
| `convert <サンプル> --partial <関数> --out <フォルダー>` | 選んだ関数だけを変換（Go と Java は未対応） | あり |

終了コードは、すべて合格なら 0、結果の違い、実行の失敗、変換の未完了があれば 1、使い方の誤りやサンドボックスが使えない場合は 2 です。すべてのオプションは `rustport --help` で確認できます。

## 安全性

rustport はモデルが書いたコードをビルドして実行します。ビルドと実行は Landlock（ファイル、TCP）、seccomp（ソケット）、リソース上限で隔離し、クレートはビルド前に検査します。`convert` にこの隔離を無効にするオプションはありません。変換後のプログラムを自分で実行するときは、隔離されません。

それでも残るリスクは [docs/sandbox.md](docs/sandbox.md) にまとめています。サンプルの `sample.toml` は任意のコマンドを実行できるので、他人から受け取ったサンプルは他人のプログラムと同じように扱ってください。脆弱性の報告方法は [SECURITY.md](SECURITY.md) にあります。

## ドキュメント

ドキュメントは今のところ韓国語のみです。

- 全体変換: [共通の流れ、オプション、レポート、TypeScript](docs/convert.md)、[Python](docs/convert-python.md)、[C](docs/convert-c.md)、[Go](docs/convert-go.md)、[Java](docs/convert-java.md)
- 部分変換: [共通の流れ、Python](docs/partial.md)、[TypeScript](docs/partial-ts.md)、[C](docs/partial-c.md)
- [サンプルの形式と判定ルール](docs/samples.md)
- [サンドボックス](docs/sandbox.md)
- [中間表現](docs/ir.md)

## コントリビューション

バグ報告と pull request を歓迎します。開発環境、チェックの方法、pull request の送り先ブランチは [CONTRIBUTING.md](CONTRIBUTING.md)（英語）にあります。issue と pull request は英語か韓国語でお願いします。

## ライセンス

[MIT](LICENSE)
